//! ION. Single-pass controls and the lunar welcome surface.
//! Painter coordinates are logical points. Input rectangles never move while pressed.
use crate::soul_gfx::{self, SdfSurfaceStyle};
use crate::theme::{
    self, active_motion_mode, active_palette, palette, MotionMode, ThemeId, ThemePalette,
};
use crate::ui_kit::{paint_icon, IconKind};
use egui::{
    pos2, vec2, Align2, Color32, CornerRadius, FontId, Painter, Pos2, Rect, Sense, Shape, Stroke,
    StrokeKind, Ui,
};
use std::f32::consts::{PI, TAU};

/// ION 04 的三态工作窗。`Home` 是欢迎/入口表面，`Together` 是完整三栏协作，
/// `Focus` 收拢边栏并为评选、Diff 与审查保留最大内容宽度。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IonWindowMode {
    Home,
    Together,
    Focus,
}

impl Default for IonWindowMode {
    fn default() -> Self {
        Self::Together
    }
}

impl IonWindowMode {
    pub const ALL: [Self; 3] = [Self::Home, Self::Together, Self::Focus];

    pub fn label(self) -> &'static str {
        match self {
            Self::Home => "回家",
            Self::Together => "陪伴",
            Self::Focus => "专注",
        }
    }

    #[cfg(test)]
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Home => "home",
            Self::Together => "together",
            Self::Focus => "focus",
        }
    }

    #[cfg(test)]
    pub fn from_str(raw: &str) -> Option<Self> {
        match raw.trim().to_ascii_lowercase().as_str() {
            "home" | "回家" | "首页" => Some(Self::Home),
            "together" | "陪伴" | "协作" => Some(Self::Together),
            "focus" | "专注" => Some(Self::Focus),
            _ => None,
        }
    }

    pub fn cycle_next(self) -> Self {
        match self {
            Self::Home => Self::Together,
            Self::Together => Self::Focus,
            Self::Focus => Self::Home,
        }
    }

    pub fn toggle_together_focus(self) -> Self {
        match self {
            Self::Focus => Self::Together,
            Self::Together | Self::Home => Self::Focus,
        }
    }
}

/// ION 04 专注态是否启用 100% 纯色实底（隐藏壁纸、关闭环境动效与 0ms 过渡）。
#[inline]
pub fn is_focus_solid_canvas(mode: IonWindowMode) -> bool {
    matches!(mode, IonWindowMode::Focus)
}

/// ION 04 三态背景壁纸/空海景通透系数（回家 100% / 陪伴 72% / 专注 0%）。
/// 保留原签名供既有契约与单测向后兼容；运行时统一走 `backdrop_opacity_for_state`。
#[inline]
pub fn backdrop_opacity_for_mode(mode: IonWindowMode) -> f32 {
    match mode {
        IonWindowMode::Home => 1.0,
        IonWindowMode::Together => 0.72,
        IonWindowMode::Focus => 0.0,
    }
}

/// ION v2.0 三态单源背景壁纸通透度（严格单源、严禁与 `effective_backdrop_opacity(true)` 二次相乘）：
/// - `Home`: `0.95`（右 58% 伴侣/立绘完整透出，配合左 90° 渐隐暗幕/雾纱护字）
/// - `Together` + 阅读/密集页：暗色 `0.31`（对齐 Codex ION-04 `.reading #sky`）、浅色 `0.25`
/// - `Together` + 非阅读过渡态：暗色 `0.58`、浅色 `0.48`
/// - `Focus`: `0.0`（100% 纯色实底，0ms 瞬切）
#[inline]
pub fn backdrop_opacity_for_state(mode: IonWindowMode, is_reading: bool, is_light: bool) -> f32 {
    match mode {
        IonWindowMode::Home => 0.95,
        IonWindowMode::Together if is_reading => {
            if is_light {
                0.25
            } else {
                0.31
            }
        }
        IonWindowMode::Together => {
            if is_light {
                0.48
            } else {
                0.58
            }
        }
        IonWindowMode::Focus => 0.0,
    }
}

/// ION v2.0 90° 水平方向三态暗幕/雾纱（GPU 顶点渐变网格，零条带、零浅色黑块）：
/// - 暗色主题：深海墨蓝暗幕（Home 左浓右完全透出 58% 人物；Together 阅读态柔和平铺护字）
/// - 浅色主题：严格使用 `tp.bg_void` 暖宣纸/瓷白雾纱，绝不在 `tp.is_light` 上叠加任何深色黑块！
pub fn paint_three_state_vignette(
    painter: &Painter,
    rect: Rect,
    mode: IonWindowMode,
    is_reading: bool,
    tp: &ThemePalette,
) {
    if is_focus_solid_canvas(mode) || rect.width() <= 1.0 || rect.height() <= 1.0 {
        return;
    }
    let base = if tp.is_light {
        tp.bg_void
    } else if tp.id == ThemeId::IonTide {
        Color32::from_rgb(0x03, 0x0B, 0x1B)
    } else {
        tp.bg_void
    };

    let stops: [(f32, u8); 5] = if tp.is_light {
        if mode == IonWindowMode::Home || !is_reading {
            [(0.0, 218), (0.24, 118), (0.46, 36), (0.68, 0), (1.0, 0)]
        } else {
            [(0.0, 168), (0.28, 184), (0.58, 192), (0.82, 138), (1.0, 88)]
        }
    } else if mode == IonWindowMode::Home || !is_reading {
        [(0.0, 232), (0.24, 112), (0.44, 38), (0.68, 0), (1.0, 0)]
    } else {
        [(0.0, 174), (0.28, 188), (0.58, 198), (0.82, 132), (1.0, 72)]
    };

    let mut mesh = egui::epaint::Mesh::default();
    for (idx, &(t, alpha)) in stops.iter().enumerate() {
        let x = rect.left() + rect.width() * t;
        let col = palette::with_alpha(base, alpha);
        mesh.colored_vertex(pos2(x, rect.top()), col);
        mesh.colored_vertex(pos2(x, rect.bottom()), col);
        if idx > 0 {
            let base_v = ((idx - 1) * 2) as u32;
            mesh.add_triangle(base_v, base_v + 1, base_v + 2);
            mesh.add_triangle(base_v + 2, base_v + 1, base_v + 3);
        }
    }
    painter.add(Shape::mesh(mesh));
}

/// ION 04 三态外舱表面不透明度（回家通透 / 陪伴柔化高对比 / 专注 255 实底）。
#[inline]
pub fn panel_surface_alpha_for_mode(mode: IonWindowMode, is_dark: bool) -> u8 {
    match mode {
        IonWindowMode::Home => {
            if is_dark {
                198
            } else {
                224
            }
        }
        IonWindowMode::Together => {
            if is_dark {
                222
            } else {
                240
            }
        }
        IonWindowMode::Focus => 255,
    }
}

/// ION 04 专注态 100% 纯色实底画布色（深色 `#040D22` / 浅色 `#FAF6EE`）。
#[inline]
pub fn focus_solid_canvas_color(is_dark: bool) -> Color32 {
    if is_dark {
        Color32::from_rgb(0x04, 0x0D, 0x22)
    } else {
        Color32::from_rgb(0xFA, 0xF6, 0xEE)
    }
}

use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::Mutex;

/// ION v6.3 五层深海潜航深度（零顶栏零侧栏一镜到底 · 全站 UI 完整重排 · 零压暗净海）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IonDepth {
    Surface = 0,
    Dialogue = 1,
    MemoryAbyss = 2,
    Workshop = 3,
    OpticsCore = 4,
}

impl Default for IonDepth {
    fn default() -> Self {
        Self::Surface
    }
}

impl IonDepth {
    pub const ALL: [Self; 5] = [
        Self::Surface,
        Self::Dialogue,
        Self::MemoryAbyss,
        Self::Workshop,
        Self::OpticsCore,
    ];

    pub fn index(self) -> usize {
        self as usize
    }

    pub fn from_index(idx: usize) -> Self {
        match idx {
            0 => Self::Surface,
            1 => Self::Dialogue,
            2 => Self::MemoryAbyss,
            3 => Self::Workshop,
            _ => Self::OpticsCore,
        }
    }

    pub fn meters(self) -> i32 {
        match self {
            Self::Surface => 0,
            Self::Dialogue => -120,
            Self::MemoryAbyss => -480,
            Self::Workshop => -800,
            Self::OpticsCore => -1200,
        }
    }

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Surface => "0m · 净海",
            Self::Dialogue => "-120m · 对话",
            Self::MemoryAbyss => "-480m · 记忆",
            Self::Workshop => "-800m · 工坊",
            Self::OpticsCore => "-1200m · 核芯",
        }
    }

    pub fn dim_bg(self) -> f32 {
        match self {
            Self::Surface => 0.0,
            Self::Dialogue => 0.0,
            Self::MemoryAbyss => 0.0,
            Self::Workshop => 0.0,
            Self::OpticsCore => 0.0,
        }
    }

    pub fn drop_gain(self) -> f32 {
        match self {
            Self::Surface => 1.00,
            Self::Dialogue => 0.30,
            Self::MemoryAbyss => 0.14,
            Self::Workshop => 0.12,
            Self::OpticsCore => 0.14,
        }
    }
}

/// ION v6.2 可扩展壁纸包分组（支持星潮 01–08 / P3R 画廊 / 本地导入自定义壁纸）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IonWallpaperPack {
    Ion8,
    P3r,
    Custom,
}

impl Default for IonWallpaperPack {
    fn default() -> Self {
        Self::Ion8
    }
}

/// ION v6.2 物理光学协议模式（5 模式，含默认「✦ 星蝶共鸣」）。
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum IonOpticsMode {
    Orbit,
    Singularity,
    Fission,
    Overdrive,
    Butterfly,
}

impl Default for IonOpticsMode {
    fn default() -> Self {
        Self::Butterfly
    }
}

impl IonOpticsMode {
    pub const ALL: [Self; 5] = [
        Self::Orbit,
        Self::Singularity,
        Self::Fission,
        Self::Overdrive,
        Self::Butterfly,
    ];

    pub fn label_zh(self) -> &'static str {
        match self {
            Self::Orbit => "潮汐公转",
            Self::Singularity => "奇点融核",
            Self::Fission => "裂变飞溅",
            Self::Overdrive => "极度夸张",
            Self::Butterfly => "星蝶共鸣",
        }
    }

    pub fn badge_en(self) -> &'static str {
        match self {
            Self::Orbit => "ORBIT",
            Self::Singularity => "SINGULARITY",
            Self::Fission => "FISSION",
            Self::Overdrive => "OVERDRIVE",
            Self::Butterfly => "BUTTERFLY",
        }
    }
}

/// ION v3.0 星潮连换画廊单条元数据（仿 P3R 侧栏色环一键切换多风格壁纸）。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct IonGalleryEntry {
    pub slug: &'static str,
    pub code: &'static str,
    pub title_zh: &'static str,
    pub mood_zh: &'static str,
    pub accent_rgb: [u8; 3],
}

pub const ION_WALLPAPER_GALLERY: [IonGalleryEntry; 8] = [
    IonGalleryEntry {
        slug: "gpt4k-cozy-knit",
        code: "01",
        title_zh: "深夜星海 · 软萌针织",
        mood_zh: "冰蓝露肩星空毛衣 · 默认主视觉",
        accent_rgb: [0x9D, 0xBE, 0xFF],
    },
    IonGalleryEntry {
        slug: "gpt4k-techwear",
        code: "02",
        title_zh: "机能光学 · 双侧高马尾",
        mood_zh: "工业光学机能外衣 · 主推连换",
        accent_rgb: [0xFF, 0xE1, 0x00],
    },
    IonGalleryEntry {
        slug: "endfield-observatory",
        code: "03",
        title_zh: "终末观测站 · 星潮领航",
        mood_zh: "极光机能观测廊道",
        accent_rgb: [0xFF, 0xD8, 0x4D],
    },
    IonGalleryEntry {
        slug: "aurora-droplet",
        code: "04",
        title_zh: "极光水珠 · 灵动特写",
        mood_zh: "近景折光轻盈星潮",
        accent_rgb: [0x74, 0xF9, 0xFF],
    },
    IonGalleryEntry {
        slug: "gpt4k-oriental-moon",
        code: "05",
        title_zh: "月华星潮 · 轻纱新中式",
        mood_zh: "双髻蓝蝶靛蓝轻纱",
        accent_rgb: [0x66, 0xE6, 0xBB],
    },
    IonGalleryEntry {
        slug: "gpt4k-street-pop",
        code: "06",
        title_zh: "星潮霓虹 · 活力街头",
        mood_zh: "虹彩雨衣双麻花辫",
        accent_rgb: [0x5E, 0xE6, 0xFF],
    },
    IonGalleryEntry {
        slug: "gpt4k-celestial-gown",
        code: "07",
        title_zh: "星穹华尔兹 · 幻想礼裙",
        mood_zh: "月冠蓝蝶星光长裙",
        accent_rgb: [0xB8, 0xA8, 0xFF],
    },
    IonGalleryEntry {
        slug: "classic-tide",
        code: "08",
        title_zh: "月蝶星潮 · 经典原画",
        mood_zh: "深海月蓝初始典藏",
        accent_rgb: [0x55, 0xF4, 0xF1],
    },
];

/// ION v3.0 光学协议可持久化实时参数（默认即概念设计满血张力）。
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct IonOpticsConfig {
    pub mode: IonOpticsMode,
    /// Snell 折射率 (`1.10..=1.85`)
    pub ior: f32,
    /// Cauchy 3 通道色散 (`0.000..=0.160`)
    pub dispersion: f32,
    /// 焦散聚光投射倍率 (`0.00..=2.00`)
    pub caustic: f32,
    /// Smooth-Min 水珠融合黏度 (`0.020..=0.180`)
    pub viscosity: f32,
    /// 全局液态面板扭曲强度 px (`0.0..=60.0`)
    pub panel_warp_px: f32,
    /// 星河与水流强度 (`0.30..=2.00`)
    pub star_flow_gain: f32,
    /// 星潮连换画廊当前壁纸索引 (`0..ION_WALLPAPER_GALLERY.len()`)
    pub wallpaper_index: usize,
    /// `0.35×` 慢镜赏析开关（v6.2）
    #[serde(default)]
    pub slow_mo: bool,
    /// 当前活跃壁纸包（`Ion8` / `P3r` / `Custom`）
    #[serde(default)]
    pub active_pack: IonWallpaperPack,
    /// 瓷白「白昼协议」开关（v6.2，无需改动 `ThemeId::IonTide` 即可实时双协议切换）
    #[serde(default)]
    pub light_mode: bool,
}

impl Default for IonOpticsConfig {
    fn default() -> Self {
        Self {
            mode: IonOpticsMode::Butterfly,
            ior: 1.52,
            dispersion: 0.095,
            caustic: 1.05,
            viscosity: 0.060,
            panel_warp_px: 34.0,
            star_flow_gain: 1.35,
            wallpaper_index: 0,
            slow_mo: false,
            active_pack: IonWallpaperPack::Ion8,
            light_mode: false,
        }
    }
}

impl IonOpticsConfig {
    // Appearance layers stay independent when resetting a motion preset.
    fn reset_optics(self) -> Self {
        Self {
            wallpaper_index: self.wallpaper_index,
            active_pack: self.active_pack,
            light_mode: self.light_mode,
            ..Self::default()
        }
    }

    pub fn sanitized(mut self) -> Self {
        let clamp_f = |v: f32, lo: f32, hi: f32, fb: f32| {
            if v.is_finite() { v.clamp(lo, hi) } else { fb }
        };
        self.ior = clamp_f(self.ior, 1.10, 1.85, 1.52);
        self.dispersion = clamp_f(self.dispersion, 0.0, 0.16, 0.095);
        self.caustic = clamp_f(self.caustic, 0.0, 2.0, 1.05);
        self.viscosity = clamp_f(self.viscosity, 0.02, 0.18, 0.060);
        self.panel_warp_px = clamp_f(self.panel_warp_px, 0.0, 60.0, 34.0);
        self.star_flow_gain = clamp_f(self.star_flow_gain, 0.30, 2.0, 1.35);
        self.wallpaper_index = self
            .wallpaper_index
            .min(ION_WALLPAPER_GALLERY.len().saturating_sub(1));
        self
    }
}

static GLOBAL_ION_OPTICS: Mutex<IonOpticsConfig> = Mutex::new(IonOpticsConfig {
    mode: IonOpticsMode::Butterfly,
    ior: 1.52,
    dispersion: 0.095,
    caustic: 1.05,
    viscosity: 0.060,
    panel_warp_px: 34.0,
    star_flow_gain: 1.35,
    wallpaper_index: 0,
    slow_mo: false,
    active_pack: IonWallpaperPack::Ion8,
    light_mode: false,
});
static ION_BURST_COUNTER: AtomicU64 = AtomicU64::new(0);
static ION_UI_FISSION_EVENT: Mutex<Option<([f32; 2], f32)>> = Mutex::new(None);
static ION_TAB_TRANSITION_EVENT: Mutex<Option<[f32; 2]>> = Mutex::new(None);
static ION_OPTICS_DIRTY: AtomicU64 = AtomicU64::new(0);
static GALLERY_SELECTION: Mutex<Option<usize>> = Mutex::new(None);
pub(crate) fn take_gallery_selection() -> Option<usize> {
    GALLERY_SELECTION.lock().ok()?.take()
}

pub const ION_TACTICAL_YELLOW: Color32 = Color32::from_rgb(0xFF, 0xE1, 0x00);
pub const ION_TACTICAL_INK: Color32 = Color32::from_rgb(0x0B, 0x11, 0x1C);

#[inline]
pub fn active_ion_optics_config() -> IonOpticsConfig {
    GLOBAL_ION_OPTICS
        .lock()
        .map(|g| *g)
        .unwrap_or_default()
}

pub fn set_active_ion_optics_config(cfg: IonOpticsConfig) {
    let clean = cfg.sanitized();
    if let Ok(mut g) = GLOBAL_ION_OPTICS.lock() {
        *g = clean;
    }
    ION_OPTICS_DIRTY.fetch_add(1, Ordering::Relaxed);
}

/// 选择星潮连换画廊指定壁纸并触发水珠融裂转场。
pub fn select_ion_gallery(index: usize, origin_uv: [f32; 2]) -> usize {
    let clamped = index.min(ION_WALLPAPER_GALLERY.len().saturating_sub(1));
    let mut cfg = active_ion_optics_config();
    cfg.wallpaper_index = clamped;
    cfg.active_pack = IonWallpaperPack::Ion8;
    if let Ok(mut slot) = GALLERY_SELECTION.lock() { *slot=Some(clamped); }
    set_active_ion_optics_config(cfg);
    emit_ion_tab_transition(origin_uv);
    emit_ion_ui_fission_burst(origin_uv, 1.45);
    clamped
}

/// 在星潮连换画廊 `01..08` 之间循环步进（支持负向回环）。
pub fn step_ion_gallery(delta: isize, origin_uv: [f32; 2]) -> usize {
    let len = ION_WALLPAPER_GALLERY.len() as isize;
    let cur = active_ion_optics_config()
        .wallpaper_index
        .min(ION_WALLPAPER_GALLERY.len().saturating_sub(1)) as isize;
    let next = (cur + delta).rem_euclid(len) as usize;
    select_ion_gallery(next, origin_uv)
}

#[inline]
pub fn ion_optics_dirty_epoch() -> u64 {
    ION_OPTICS_DIRTY.load(Ordering::Relaxed)
}

#[inline]
pub fn request_ion_singularity_burst() {
    ION_BURST_COUNTER.fetch_add(1, Ordering::Relaxed);
}

#[inline]
pub fn take_ion_singularity_burst_requests() -> u64 {
    ION_BURST_COUNTER.swap(0, Ordering::Relaxed)
}

#[inline]
pub fn emit_ion_ui_fission_burst(uv: [f32; 2], strength: f32) {
    if let Ok(mut g) = ION_UI_FISSION_EVENT.lock() {
        let clamped_uv = [uv[0].clamp(0.0, 1.0), uv[1].clamp(0.0, 1.0)];
        let s = strength.clamp(0.25, 1.8);
        *g = Some(match *g {
            Some((prev_uv, prev_s)) if prev_s > s => (prev_uv, prev_s),
            _ => (clamped_uv, s),
        });
    }
}

#[inline]
pub fn drain_ion_ui_fission_burst() -> Option<([f32; 2], f32)> {
    ION_UI_FISSION_EVENT.lock().ok().and_then(|mut g| g.take())
}

#[inline]
pub fn emit_ion_tab_transition(origin_uv: [f32; 2]) {
    if let Ok(mut g) = ION_TAB_TRANSITION_EVENT.lock() {
        *g = Some([origin_uv[0].clamp(0.0, 1.0), origin_uv[1].clamp(0.0, 1.0)]);
    }
}

#[inline]
pub fn drain_ion_tab_transition() -> Option<[f32; 2]> {
    ION_TAB_TRANSITION_EVENT.lock().ok().and_then(|mut g| g.take())
}

#[inline]
pub fn is_ion_preset_active() -> bool {
    theme::active_ui_preset_id() == "ion-star-tide"
}

pub fn active(tp: &ThemePalette) -> bool {
    // Navigation belongs to is_ion_preset_active(). Only a compatible
    // surface may request the optical treatments inside that shell.
    is_ion_preset_active() && !theme::is_low_power_lite_mode()
        && theme::active_effective_surface_style(tp) == theme::SurfaceStyleOverride::LiquidGlass
}

/// 渲染 ION 概念设计同款「光学协议控制台」（2×2 模式 + 6 滑杆 + 奇点爆发 + 恢复默认），
/// 供主题中心预设 03 卡片区与顶栏快捷弹层共同复用。
pub fn render_ion_optics_control_panel(
    ui: &mut Ui,
    tp: &ThemePalette,
    compact: bool,
) -> Option<IonOpticsConfig> {
    let mut cfg = active_ion_optics_config();
    let mut changed = false;
    let mut gallery_already_committed = false;
    let focus_solid = is_focus_solid_canvas(theme::active_ion_window_mode());
    let live_optics = !focus_solid
        && !theme::is_low_power_lite_mode()
        && active_motion_mode() != MotionMode::Off;

    let frame_resp = egui::Frame::NONE
        .inner_margin(egui::Margin::same(0))
        .show(ui, |ui| {
            let inner_bg = if tp.is_light {
                palette::with_alpha(tp.surface_1, 240)
            } else {
                Color32::from_rgba_unmultiplied(8, 22, 42, if focus_solid { 255 } else { 226 })
            };
            let bg_slot = ui.painter().add(Shape::Noop);
            let inner = egui::Frame::NONE
                .inner_margin(egui::Margin::symmetric(if compact { 12 } else { 14 }, if compact { 10 } else { 12 }))
                .show(ui, |ui| {
                    // The inner frame has already deducted both horizontal margins.
                    let panel_w = ui.available_width().max(1.0);
                    ui.set_max_width(panel_w);
                    // Header with -45° subtle diagonal hatch + #FFE100 live mode badge
                    let (hdr_rect, _) = ui.allocate_exact_size(vec2(ui.available_width(), 28.0), Sense::hover());
                    let hp = ui.painter().with_clip_rect(hdr_rect);
                    let hatch_col = palette::with_alpha(tp.accent_primary, 24);
                    let mut hx = hdr_rect.left() - hdr_rect.height();
                    while hx < hdr_rect.right() + hdr_rect.height() {
                        hp.line_segment(
                            [pos2(hx, hdr_rect.bottom()), pos2(hx + hdr_rect.height(), hdr_rect.top())],
                            Stroke::new(3.0_f32, hatch_col),
                        );
                        hx += 12.0;
                    }
                    hp.line_segment(
                        [hdr_rect.left_bottom(), hdr_rect.right_bottom()],
                        Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 92)),
                    );
                    hp.text(
                        pos2(hdr_rect.left() + 8.0, hdr_rect.center().y),
                        Align2::LEFT_CENTER,
                        "光学协议控制台",
                        FontId::proportional(13.0),
                        tp.text_primary,
                    );
                    let badge_text = cfg.mode.badge_en();
                    let badge_w = (badge_text.len() as f32 * 7.8 + 16.0).max(58.0);
                    let badge_r = Rect::from_min_size(
                        pos2(hdr_rect.right() - badge_w - 4.0, hdr_rect.center().y - 10.0),
                        vec2(badge_w, 20.0),
                    );
                    let bp_pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                        badge_r,
                        soul_gfx::ClipShape::Chamfer45 { corners: [5.0, 0.0, 5.0, 0.0] },
                    );
                    hp.add(Shape::convex_polygon(bp_pts, ION_TACTICAL_YELLOW, Stroke::NONE));
                    hp.text(
                        badge_r.center(),
                        Align2::CENTER_CENTER,
                        badge_text,
                        FontId::monospace(11.0),
                        ION_TACTICAL_INK,
                    );

                    ui.add_space(10.0);

                    // 5-Mode selector (with Butterfly spanning highlight)
                    let gap = 6.0;
                    let cols = if panel_w < 158.0 { 1 } else if panel_w < 236.0 { 2 }
                        else if compact || panel_w < 520.0 { 3 } else { 5 };
                    let btn_w = ((panel_w - gap * (cols - 1) as f32) / cols as f32).floor().max(1.0);
                    egui::Grid::new(ui.id().with("ion_optics_modes"))
                        .spacing(vec2(gap, gap))
                        .show(ui, |ui| {
                            for (i, mode) in IonOpticsMode::ALL.iter().enumerate() {
                                let selected = cfg.mode == *mode;
                                let (br, bresp) = ui.allocate_exact_size(vec2(btn_w, 28.0), Sense::click());
                                if bresp.hovered() {
                                    ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                                }
                                let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                                    br,
                                    soul_gfx::ClipShape::Chamfer45 { corners: [6.0, 1.5, 6.0, 1.5] },
                                );
                                let fill = if selected {
                                    if *mode == IonOpticsMode::Butterfly {
                                        Color32::from_rgb(0x55, 0xF4, 0xF1)
                                    } else {
                                        ION_TACTICAL_YELLOW
                                    }
                                } else if bresp.hovered() {
                                    palette::with_alpha(tp.accent_primary, 42)
                                } else {
                                    palette::with_alpha(tp.bg_input, 210)
                                };
                                let stroke = if selected {
                                    Stroke::new(1.1_f32, ION_TACTICAL_YELLOW)
                                } else {
                                    Stroke::new(0.9_f32, palette::with_alpha(tp.hairline, bresp.hovered().then_some(220).unwrap_or(140)))
                                };
                                ui.painter().add(Shape::convex_polygon(pts, fill, stroke));
                                ui.painter().text(
                                    br.center(),
                                    Align2::CENTER_CENTER,
                                    mode.label_zh(),
                                    FontId::proportional(12.0),
                                    if selected { ION_TACTICAL_INK } else { tp.text_primary },
                                );
                                if bresp.clicked() {
                                    cfg.mode = *mode;
                                    changed = true;
                                    if matches!(*mode, IonOpticsMode::Fission | IonOpticsMode::Overdrive | IonOpticsMode::Butterfly) {
                                        request_ion_singularity_burst();
                                    }
                                    let screen = ui.ctx().screen_rect();
                                    let uv = [
                                        ((br.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                                        ((br.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                                    ];
                                    emit_ion_ui_fission_burst(uv, 1.0);
                                }
                                if (i + 1) % cols == 0 {
                                    ui.end_row();
                                }
                            }
                        });

                    ui.add_space(10.0);

                    // 6 concept sliders (2 columns on wide screens, 1 column in compact popover)
                    let two_col = !compact && ui.available_width() >= 540.0;
                    let slider_row = |ui: &mut Ui, label: &str, val_txt: String, v: &mut f32, range: std::ops::RangeInclusive<f32>, step: f64| -> bool {
                        let mut hit = false;
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 2.0;
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(label).size(11.8).color(tp.text_secondary));
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    ui.label(crate::ui_kit::mono_meta(val_txt, 11.8, tp.accent_primary));
                                });
                            });
                            let sl = egui::Slider::new(v, range)
                                .step_by(step)
                                .show_value(false)
                                .trailing_fill(true);
                            let width = ui.available_width().max(1.0);
                            ui.spacing_mut().slider_width = width;
                            let r = ui.add_sized(vec2(width, 18.0), sl);
                            if r.changed() {
                                hit = true;
                            }
                        });
                        hit
                    };

                    ui.scope(|ui| {
                        let visuals = ui.visuals_mut();
                        visuals.widgets.inactive.bg_fill = palette::with_alpha(tp.bg_input, 220);
                        visuals.widgets.hovered.bg_fill = palette::with_alpha(tp.accent_primary, 96);
                        visuals.widgets.active.bg_fill = ION_TACTICAL_YELLOW;
                        visuals.selection.bg_fill = palette::with_alpha(tp.accent_primary, 190);
                        if two_col {
                            let half = (ui.available_width() - 18.0) * 0.5;
                            ui.columns(2, |cols| {
                                cols[0].set_max_width(half);
                                cols[1].set_max_width(half);
                                changed |= slider_row(&mut cols[0], "折射率 · Snell IOR", format!("{:.2}", cfg.ior), &mut cfg.ior, 1.10..=1.85, 0.01);
                                cols[0].add_space(6.0);
                                changed |= slider_row(&mut cols[0], "焦散聚光投射", format!("{:.2}×", cfg.caustic), &mut cfg.caustic, 0.0..=2.0, 0.05);
                                cols[0].add_space(6.0);
                                changed |= slider_row(&mut cols[0], "全局液态面板扭曲", format!("{:.0} px", cfg.panel_warp_px), &mut cfg.panel_warp_px, 0.0..=60.0, 1.0);

                                changed |= slider_row(&mut cols[1], "物理色散 · Cauchy RGB", format!("{:.3}", cfg.dispersion), &mut cfg.dispersion, 0.0..=0.16, 0.005);
                                cols[1].add_space(6.0);
                                changed |= slider_row(&mut cols[1], "水珠融合黏度 · smin", format!("{:.3}", cfg.viscosity), &mut cfg.viscosity, 0.02..=0.18, 0.005);
                                cols[1].add_space(6.0);
                                changed |= slider_row(&mut cols[1], "星河与水流强度", format!("{:.2}×", cfg.star_flow_gain), &mut cfg.star_flow_gain, 0.30..=2.0, 0.05);
                            });
                        } else {
                            changed |= slider_row(ui, "折射率 · Snell IOR", format!("{:.2}", cfg.ior), &mut cfg.ior, 1.10..=1.85, 0.01);
                            changed |= slider_row(ui, "物理色散 · Cauchy RGB", format!("{:.3}", cfg.dispersion), &mut cfg.dispersion, 0.0..=0.16, 0.005);
                            changed |= slider_row(ui, "焦散聚光投射", format!("{:.2}×", cfg.caustic), &mut cfg.caustic, 0.0..=2.0, 0.05);
                            changed |= slider_row(ui, "水珠融合黏度 · smin", format!("{:.3}", cfg.viscosity), &mut cfg.viscosity, 0.02..=0.18, 0.005);
                            changed |= slider_row(ui, "全局液态面板扭曲", format!("{:.0} px", cfg.panel_warp_px), &mut cfg.panel_warp_px, 0.0..=60.0, 1.0);
                            changed |= slider_row(ui, "星河与水流强度", format!("{:.2}×", cfg.star_flow_gain), &mut cfg.star_flow_gain, 0.30..=2.0, 0.05);
                        }
                    });

                    ui.add_space(10.0);
                    ui.horizontal_wrapped(|ui| {
                        let slow_w = 88.0;
                        let reset_w = 82.0;
                        let spacing = ui.spacing().item_spacing.x;
                        let available = ui.available_width();
                        let rest = available - slow_w - reset_w - 2.0 * spacing;
                        let burst_w = if rest >= 110.0 { rest.floor() } else { available };
                        let (br, bresp) = ui.allocate_exact_size(vec2(burst_w, 32.0), Sense::click());
                        if bresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let bpts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                            br,
                            soul_gfx::ClipShape::Chamfer45 { corners: [8.0, 2.0, 8.0, 2.0] },
                        );
                        let bfill = if bresp.hovered() {
                            Color32::from_rgb(0xFF, 0xEC, 0x4A)
                        } else {
                            ION_TACTICAL_YELLOW
                        };
                        ui.painter().add(Shape::convex_polygon(bpts, bfill, Stroke::NONE));
                        ui.painter().text(
                            br.center(),
                            Align2::CENTER_CENTER,
                            "触发奇点潮涌爆发",
                            FontId::proportional(12.2),
                            ION_TACTICAL_INK,
                        );
                        if bresp.clicked() {
                            request_ion_singularity_burst();
                            emit_ion_ui_fission_burst([0.5, 0.5], 1.55);
                        }

                        let (sr, sresp) = ui.allocate_exact_size(vec2(slow_w, 32.0), Sense::click());
                        if sresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let spts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                            sr,
                            soul_gfx::ClipShape::Chamfer45 { corners: [6.0, 2.0, 6.0, 2.0] },
                        );
                        ui.painter().add(Shape::convex_polygon(
                            spts,
                            if cfg.slow_mo {
                                ION_TACTICAL_YELLOW
                            } else if sresp.hovered() {
                                palette::with_alpha(tp.accent_primary, 42)
                            } else {
                                palette::with_alpha(tp.bg_input, 200)
                            },
                            Stroke::new(0.9_f32, if cfg.slow_mo { ION_TACTICAL_YELLOW } else { palette::with_alpha(tp.hairline, 180) }),
                        ));
                        ui.painter().text(
                            sr.center(),
                            Align2::CENTER_CENTER,
                            "0.35× 慢镜",
                            FontId::proportional(11.6),
                            if cfg.slow_mo { ION_TACTICAL_INK } else { tp.text_primary },
                        );
                        if sresp.clicked() {
                            cfg.slow_mo = !cfg.slow_mo;
                            changed = true;
                        }

                        let (rr, rresp) = ui.allocate_exact_size(vec2(reset_w, 32.0), Sense::click());
                        if rresp.hovered() {
                            ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                        }
                        let rpts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                            rr,
                            soul_gfx::ClipShape::Chamfer45 { corners: [6.0, 2.0, 6.0, 2.0] },
                        );
                        ui.painter().add(Shape::convex_polygon(
                            rpts,
                            if rresp.hovered() { palette::with_alpha(tp.accent_primary, 42) } else { palette::with_alpha(tp.bg_input, 200) },
                            Stroke::new(0.9_f32, palette::with_alpha(tp.hairline, 180)),
                        ));
                        ui.painter().text(
                            rr.center(),
                            Align2::CENTER_CENTER,
                            "恢复默认",
                            FontId::proportional(12.0),
                            tp.text_primary,
                        );
                        if rresp.clicked() {
                            cfg = cfg.reset_optics();
                            changed = true;
                        }
                    });

                    // Theme Center has its own Wallpaper tab. The standalone
                    // quick palette keeps its existing wallpaper shortcuts.
                    if !compact { return; }
                    ui.add_space(10.0);
                    ui.painter().line_segment(
                        [
                            pos2(ui.max_rect().left(), ui.cursor().top()),
                            pos2(ui.max_rect().right(), ui.cursor().top()),
                        ],
                        Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 110)),
                    );
                    ui.add_space(8.0);

                    let cur_entry = &ION_WALLPAPER_GALLERY
                        [cfg.wallpaper_index.min(ION_WALLPAPER_GALLERY.len() - 1)];
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(6.0, 4.0);
                        ui.label(
                            crate::ui_kit::bold_text("星潮连换画廊 · 01–08", 12.0, tp.text_primary),
                        );
                        ui.label(
                            egui::RichText::new(format!(
                                "{}/08 · {}",
                                cur_entry.code, cur_entry.title_zh
                            ))
                            .size(11.5)
                            .color(tp.accent_primary),
                        );
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(5.0, 5.0);
                        let nav_btn = |ui: &mut Ui, label: &str, min_w: f32, active_btn: bool| -> egui::Response {
                            let (nr, nresp) = ui.allocate_exact_size(vec2(min_w, 24.0), Sense::click());
                            if nresp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let npts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                                nr,
                                soul_gfx::ClipShape::Chamfer45 { corners: [5.0, 1.5, 5.0, 1.5] },
                            );
                            let nfill = if active_btn {
                                ION_TACTICAL_YELLOW
                            } else if nresp.hovered() {
                                palette::with_alpha(tp.accent_primary, 48)
                            } else {
                                palette::with_alpha(tp.bg_input, 205)
                            };
                            let nstroke = if active_btn {
                                Stroke::new(1.0_f32, ION_TACTICAL_YELLOW)
                            } else {
                                Stroke::new(0.8_f32, palette::with_alpha(tp.hairline, 155))
                            };
                            ui.painter().add(Shape::convex_polygon(npts, nfill, nstroke));
                            ui.painter().text(
                                nr.center(),
                                Align2::CENTER_CENTER,
                                label,
                                FontId::monospace(11.0),
                                if active_btn { ION_TACTICAL_INK } else { tp.text_primary },
                            );
                            nresp
                        };
                        let screen = ui.ctx().screen_rect();
                        let uv_of = |r: Rect| {
                            [
                                ((r.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                                ((r.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                            ]
                        };
                        let prev_r = nav_btn(ui, "< 上一张", 66.0, false);
                        if prev_r.clicked() {
                            let next = step_ion_gallery(-1, uv_of(prev_r.rect));
                            cfg.wallpaper_index = next;
                            gallery_already_committed = true;
                        }
                        let next_r = nav_btn(ui, "下一张 >", 66.0, false);
                        if next_r.clicked() {
                            let next = step_ion_gallery(1, uv_of(next_r.rect));
                            cfg.wallpaper_index = next;
                            gallery_already_committed = true;
                        }
                        let rand_r = nav_btn(ui, "随机", 46.0, false);
                        if rand_r.clicked() {
                            let ticks = (ui.input(|i| i.time) * 1000.0) as usize;
                            let mut pick = (ticks ^ (cfg.wallpaper_index.wrapping_mul(13) + 3))
                                % ION_WALLPAPER_GALLERY.len();
                            if pick == cfg.wallpaper_index {
                                pick = (pick + 1) % ION_WALLPAPER_GALLERY.len();
                            }
                            cfg.wallpaper_index = select_ion_gallery(pick, uv_of(rand_r.rect));
                            gallery_already_committed = true;
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                        let screen = ui.ctx().screen_rect();
                        for (idx, entry) in ION_WALLPAPER_GALLERY.iter().enumerate() {
                            let selected = idx == cfg.wallpaper_index;
                            let (cr, cresp) = ui.allocate_exact_size(vec2(32.0, 22.0), Sense::click());
                            if cresp.hovered() {
                                ui.ctx().set_cursor_icon(egui::CursorIcon::PointingHand);
                            }
                            let cpts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
                                cr,
                                soul_gfx::ClipShape::Chamfer45 { corners: [4.5, 1.0, 4.5, 1.0] },
                            );
                            let accent = Color32::from_rgb(
                                entry.accent_rgb[0],
                                entry.accent_rgb[1],
                                entry.accent_rgb[2],
                            );
                            let cfill = if selected {
                                ION_TACTICAL_YELLOW
                            } else if cresp.hovered() {
                                palette::with_alpha(accent, 52)
                            } else {
                                palette::with_alpha(tp.bg_input, 200)
                            };
                            let cstroke = if selected {
                                Stroke::new(1.0_f32, ION_TACTICAL_YELLOW)
                            } else {
                                Stroke::new(0.8_f32, palette::with_alpha(accent, if cresp.hovered() { 215 } else { 110 }))
                            };
                            ui.painter().add(Shape::convex_polygon(cpts, cfill, cstroke));
                            ui.painter().text(
                                cr.center(),
                                Align2::CENTER_CENTER,
                                entry.code,
                                FontId::monospace(11.0),
                                if selected { ION_TACTICAL_INK } else { tp.text_primary },
                            );
                            if cresp
                                .on_hover_text(format!("{} {} · {}", entry.code, entry.title_zh, entry.mood_zh))
                                .clicked()
                            {
                                let uv = [
                                    ((cr.center().x - screen.left()) / screen.width().max(1.0)).clamp(0.0, 1.0),
                                    ((cr.center().y - screen.top()) / screen.height().max(1.0)).clamp(0.0, 1.0),
                                ];
                                cfg.wallpaper_index = select_ion_gallery(idx, uv);
                                gallery_already_committed = true;
                            }
                        }
                    });
                });

            let rect = inner.response.rect;
            let mut st = SdfSurfaceStyle::from_theme(tp, None, Some(inner_bg), Some(tp.accent_primary), None, true, None);
            st.shape = soul_gfx::ClipShape::Chamfer45 { corners: [12.0, 3.0, 12.0, 3.0] };
            st.border_width = 1.05;
            st.border_color = palette::with_alpha(tp.accent_primary, 165);
            st.border_color_alt = palette::with_alpha(tp.accent_secondary, 150);
            if live_optics {
                st = st.with_outer_l1_glass(tp);
                st.dual_rail_glow = 0.24;
                st.caustic_gain = 0.85;
                st.ion_tactical_ticks = 0.90;
                st.surface_role = soul_gfx::SurfaceRole::FloatingChrome;
            }
            let bg_shapes = soul_gfx::build_sdf_surface_shapes(rect, &st);
            ui.painter().set(bg_slot, Shape::Vec(bg_shapes));
        });
    let _ = frame_resp;

    if changed {
        cfg = cfg.sanitized();
        set_active_ion_optics_config(cfg);
        ui.ctx().request_repaint();
        Some(cfg)
    } else if gallery_already_committed {
        ui.ctx().request_repaint();
        Some(active_ion_optics_config())
    } else {
        None
    }
}

/// 灵境舞台概念同款 4 格实时光学遥测条（`IOR | DISP | CAUSTIC | VISC`，左挂 2px `#FFE100` 标条）。
pub fn paint_ion_telemetry_strip(p: &Painter, origin: Pos2, width: f32, tp: &ThemePalette) {
    if width < 220.0 {
        return;
    }
    let cfg = active_ion_optics_config();
    let gap = 6.0;
    let cw = (width - gap * 3.0) / 4.0;
    let ch = 36.0;
    let items = [
        ("IOR", format!("{:.2}", cfg.ior)),
        ("DISP", format!("{:.3}", cfg.dispersion)),
        ("CAUSTIC", format!("{:.2}×", cfg.caustic)),
        ("VISC", format!("{:.3}", cfg.viscosity)),
    ];
    for (i, (k, v)) in items.iter().enumerate() {
        let cr = Rect::from_min_size(pos2(origin.x + i as f32 * (cw + gap), origin.y), vec2(cw, ch));
        let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
            cr,
            soul_gfx::ClipShape::Chamfer45 { corners: [5.0, 0.0, 5.0, 0.0] },
        );
        let cell_bg = if tp.is_light {
            palette::with_alpha(tp.surface_1, 232)
        } else {
            Color32::from_rgba_unmultiplied(8, 22, 42, 198)
        };
        p.add(Shape::convex_polygon(
            pts,
            cell_bg,
            Stroke::new(0.85_f32, palette::with_alpha(tp.accent_primary, 96)),
        ));
        p.line_segment(
            [pos2(cr.left() + 0.5, cr.top() + 5.0), pos2(cr.left() + 0.5, cr.bottom() - 1.0)],
            Stroke::new(2.2_f32, ION_TACTICAL_YELLOW),
        );
        p.text(
            pos2(cr.left() + 9.0, cr.top() + 11.0),
            Align2::LEFT_CENTER,
            *k,
            FontId::monospace(11.0),
            palette::with_alpha(tp.text_secondary, 225),
        );
        p.text(
            pos2(cr.left() + 9.0, cr.top() + 25.0),
            Align2::LEFT_CENTER,
            v.as_str(),
            FontId::monospace(12.2),
            tp.text_primary,
        );
    }
}

#[cfg(test)]
mod ion_04_tests {
    use super::{
        backdrop_opacity_for_mode, focus_solid_canvas_color, is_focus_solid_canvas,
        panel_surface_alpha_for_mode, IonWindowMode,
    };
    use egui::Color32;

    #[test]
    fn ion_04_modes_roundtrip_and_focus_toggle() {
        assert_eq!(IonWindowMode::default(), IonWindowMode::Together);
        assert_eq!(IonWindowMode::Home.label(), "回家");
        assert_eq!(IonWindowMode::Together.label(), "陪伴");
        assert_eq!(IonWindowMode::Focus.label(), "专注");
        assert_eq!(IonWindowMode::Home.cycle_next(), IonWindowMode::Together);
        assert_eq!(IonWindowMode::Together.cycle_next(), IonWindowMode::Focus);
        assert_eq!(IonWindowMode::Focus.cycle_next(), IonWindowMode::Home);
        assert_eq!(IonWindowMode::from_str(IonWindowMode::Home.as_str()), Some(IonWindowMode::Home));
        assert_eq!(IonWindowMode::from_str(IonWindowMode::Together.as_str()), Some(IonWindowMode::Together));
        assert_eq!(IonWindowMode::from_str(IonWindowMode::Focus.as_str()), Some(IonWindowMode::Focus));
        assert_eq!(IonWindowMode::from_str("unknown"), None);
        assert_eq!(IonWindowMode::Together.toggle_together_focus(), IonWindowMode::Focus);
        assert_eq!(IonWindowMode::Focus.toggle_together_focus(), IonWindowMode::Together);
        let encoded = serde_json::to_string(&IonWindowMode::Focus).unwrap();
        assert_eq!(serde_json::from_str::<IonWindowMode>(&encoded).unwrap(), IonWindowMode::Focus);
    }

    #[test]
    fn ion_04_rendering_contract_helpers_match_spec() {
        assert!(!is_focus_solid_canvas(IonWindowMode::Home));
        assert!(!is_focus_solid_canvas(IonWindowMode::Together));
        assert!(is_focus_solid_canvas(IonWindowMode::Focus));

        assert!((backdrop_opacity_for_mode(IonWindowMode::Home) - 1.0).abs() < 1e-6);
        assert!((backdrop_opacity_for_mode(IonWindowMode::Together) - 0.72).abs() < 1e-6);
        assert!((backdrop_opacity_for_mode(IonWindowMode::Focus) - 0.0).abs() < 1e-6);

        assert!((super::backdrop_opacity_for_state(IonWindowMode::Home, false, false) - 0.95).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Together, true, false) - 0.31).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Together, true, true) - 0.25).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Together, false, false) - 0.58).abs() < 1e-6);
        assert!((super::backdrop_opacity_for_state(IonWindowMode::Focus, true, false) - 0.0).abs() < 1e-6);

        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Home, true), 198);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Home, false), 224);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Together, true), 222);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Together, false), 240);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Focus, true), 255);
        assert_eq!(panel_surface_alpha_for_mode(IonWindowMode::Focus, false), 255);

        assert_eq!(focus_solid_canvas_color(true), Color32::from_rgb(0x04, 0x0D, 0x22));
        assert_eq!(focus_solid_canvas_color(false), Color32::from_rgb(0xFA, 0xF6, 0xEE));
    }

    #[test]
    fn ion_active_accepts_liquid_glass_manifest_style_only() {
        use crate::theme;
        use crate::soul_gfx::SdfSurfaceStyle;
        use crate::theme::{
            active_theme_overrides, set_active_theme_overrides, set_low_power_lite_mode,
            is_low_power_lite_mode, SurfaceStyleOverride, ThemeId, ThemeOverrides,
        };

        let _lock = crate::theme::TEST_GLOBAL_THEME_LOCK
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        let saved_ov = active_theme_overrides();
        let preset = theme::active_ui_preset();
        theme::set_active_ui_preset(crate::ui_preset::UiPreset::IonStarTide);
        let saved_lite = is_low_power_lite_mode();
        let saved_mode = crate::theme::active_ion_window_mode();
        let saved_motion = crate::theme::active_motion_mode();
        set_low_power_lite_mode(false);
        crate::theme::set_active_ion_window_mode(IonWindowMode::Together);
        let tp = ThemeId::IonTide.palette();

        let run = |style: Option<SurfaceStyleOverride>| {
            let ov = ThemeOverrides {
                surface_style: style,
                motion_mode: crate::theme::MotionMode::Full,
                ..ThemeOverrides::default()
            };
            set_active_theme_overrides(ov);
            let is_act = super::active(&tp);
            let base = SdfSurfaceStyle::from_theme(&tp, None, None, None, None, true, None);
            let outer = base.clone().with_outer_l1_glass(&tp);
            let inner = base.with_inner_l1_glass(&tp, 0.85);
            (is_act, outer.ion_frost, outer.caustic_gain, inner.ion_frost)
        };

        let (act_none, of_none, cg_none, if_none) = run(None);
        let (act_lg, of_lg, cg_lg, if_lg) = run(Some(SurfaceStyleOverride::LiquidGlass));
        let (act_ch, of_ch, cg_ch, if_ch) = run(Some(SurfaceStyleOverride::Chamfer));
        let shell_unchanged = super::is_ion_preset_active();
        theme::set_active_ui_preset(crate::ui_preset::UiPreset::Classic);
        let (on_classic, outer_classic, gain_classic, inner_classic) = run(None);
        theme::set_active_ui_preset(preset);

        set_active_theme_overrides(saved_ov);
        set_low_power_lite_mode(saved_lite);
        crate::theme::set_active_ion_window_mode(saved_mode);
        crate::theme::set_active_motion_mode(saved_motion);

        assert!(shell_unchanged);
        assert!(!on_classic && outer_classic == 0.0 && gain_classic == 0.0 && inner_classic == 0.0);
        assert!(act_none && of_none > 0.0 && cg_none > 0.0 && if_none > 0.0);
        assert!(act_lg && of_lg > 0.0 && cg_lg > 0.0 && if_lg > 0.0);
        assert!(!act_ch && of_ch == 0.0 && cg_ch == 0.0 && if_ch == 0.0);
    }
}

/// Place a foreground line on a high-contrast rounded key. Reflect the accent
/// at the top edge without revealing the background through the text.
pub fn key(p: &Painter, rect: Rect, color: Color32, hover: f32, pressed: bool) -> Color32 {
    let tp = active_palette();
    let fill = palette::mix_color(color, tp.text_primary, 0.08 + 0.14 * hover, 255);
    let inset = if pressed && active_motion_mode() == MotionMode::Full {
        1.1
    } else {
        0.0
    };
    let r = rect.shrink(inset);
    let radius = (r.height() * 0.46).min(16.);
    let cr = CornerRadius::same(radius.round() as u8);
    // 液态焦散外晕：悬停双光轨冰青/星蓝轻辉
    p.rect_filled(
        r.translate(vec2(0., 1.6)).expand(1.2 + 1.4 * hover),
        cr,
        palette::with_alpha(color, (24. + hover * 34.) as u8),
    );
    if hover > 0.05 {
        p.rect_stroke(
            r.expand(1.5),
            cr,
            Stroke::new(
                1.0_f32,
                palette::with_alpha(tp.accent_secondary, (42. * hover) as u8),
            ),
            StrokeKind::Outside,
        );
    }
    p.rect_filled(r, cr, fill);
    // 顶边 1px 镜面高光折射丝
    let spec_y = r.top() + 1.0;
    let spec_pad = (radius * 0.65).min(r.width() * 0.25);
    p.line_segment(
        [pos2(r.left() + spec_pad, spec_y), pos2(r.right() - spec_pad, spec_y)],
        Stroke::new(
            1.0_f32,
            palette::with_alpha(Color32::WHITE, (118. + 78. * hover) as u8),
        ),
    );
    p.rect_stroke(
        r,
        cr,
        Stroke::new(
            0.95_f32,
            palette::mix_color(
                palette::with_alpha(tp.text_primary, 118),
                Color32::from_rgb(0xFF, 0xE1, 0x00),
                0.28 * hover,
                (128. + 84. * hover) as u8,
            ),
        ),
        StrokeKind::Inside,
    );
    theme::contrast_on(fill)
}

fn ray(p: &Painter, q: Pos2, size: f32, ink: Color32) {
    for s in [1., -1.] {
        p.add(Shape::convex_polygon(
            vec![
                q + vec2(0., size * s),
                q + vec2(size * 0.15, 0.),
                q + vec2(-size * 0.15, 0.),
            ],
            ink,
            Stroke::NONE,
        ));
        p.add(Shape::convex_polygon(
            vec![
                q + vec2(size * 0.7 * s, 0.),
                q + vec2(0., size * 0.18),
                q + vec2(0., -size * 0.18),
            ],
            ink,
            Stroke::NONE,
        ));
    }
}

/// Elliptical radial wash. A single triangle fan keeps the falloff smooth
/// even over HDR desktops and avoids stacking translucent disks.
fn soft_spot(p: &Painter, center: Pos2, radii: egui::Vec2, tint: Color32) {
    let mut fan = egui::epaint::Mesh::default();
    fan.colored_vertex(center, tint);
    for j in 0..=56u32 {
        let a = TAU * (j as f32 / 56.);
        fan.colored_vertex(
            center + radii * vec2(a.cos(), a.sin()),
            Color32::TRANSPARENT,
        );
        if j > 0 {
            fan.add_triangle(0, j, j + 1);
        }
    }
    p.add(Shape::mesh(fan));
}

/// Keep the stage artwork local to its own viewport, and let the light
/// from that stage fade out across the conversation instead.
pub fn tide_light(p: &Painter, rect: Rect, tp: &ThemePalette, opacity: f32) {
    let p = p.with_clip_rect(rect);
    let size = rect.size();
    for (x, y, w, h, c, k) in [
        (0.67, 0.20, 0.55, 0.67, tp.accent_secondary, 0.46),
        (0.42, 0.97, 0.41, 0.35, tp.accent_primary, 0.22),
        (0.09, -0.05, 0.34, 0.52, tp.accent_secondary, 0.24),
    ] {
        soft_spot(
            &p,
            rect.min + vec2(x, y) * size,
            vec2(w, h) * size,
            palette::mix_color(tp.bg_void, c, k * opacity.clamp(0., 1.), 245),
        );
    }
}

/// One moon, a fine inclined orbit and the six intervals of the opening theme.
/// The lit limb is a single non-overlapping strip with a one-pixel feather.
#[allow(dead_code)]
pub fn moon(p: &Painter, center: Pos2, r: f32, progress: f32, tp: &ThemePalette) {
    if !r.is_finite() || r < 6.0 {
        return;
    }
    let xy = |x: f32, y: f32| center + vec2(0.91 * x + 0.4146 * y, -0.4146 * x + 0.91 * y) * r;
    let orbit = |t: f32| xy(2.45 * t.cos(), 0.50 * t.sin());
    let arc = |from: f32, to: f32, ink: Color32| {
        let path = (0..=56)
            .map(|i| orbit(from + (to - from) * i as f32 / 56.))
            .collect();
        p.add(Shape::line(path, Stroke::new(0.85_f32, ink)));
    };
    soft_spot(
        p,
        center,
        vec2(2.25, 1.85) * r,
        palette::mix_color(tp.bg_void, tp.accent_secondary, 0.47, 245),
    );
    arc(
        PI,
        TAU,
        palette::mix_color(tp.surface_2, tp.accent_secondary, 0.68, 154),
    );
    p.circle_filled(
        center,
        r,
        palette::mix_color(tp.surface_0, tp.accent_secondary, 0.09, 255),
    );
    soft_spot(
        p,
        xy(-0.45, 0.30),
        vec2(1.12, 1.04) * r,
        palette::mix_color(tp.surface_1, tp.accent_secondary, 0.39, 220),
    );
    let mut mesh = egui::epaint::Mesh::default();
    let feather = 0.97 / (r * p.pixels_per_point()).max(1.);
    for j in 0..=56u32 {
        let t = j as f32 / 56.;
        let x = -(t * PI).sin();
        let y = (t * PI).cos();
        let terminator = x * (0.66 - 0.12 * (t * PI).sin());
        let silver = palette::mix_color(
            tp.accent_secondary,
            tp.text_primary,
            0.37 + 0.62 * (t * PI).sin(),
            255,
        );
        mesh.colored_vertex(xy(x - feather, y), Color32::TRANSPARENT);
        mesh.colored_vertex(xy(x, y), silver);
        mesh.colored_vertex(
            xy(terminator, y),
            palette::mix_color(tp.accent_secondary, tp.accent_highlight, 1. - t, 250),
        );
        mesh.colored_vertex(xy(terminator + feather, y), Color32::TRANSPARENT);
        if j > 0 {
            for k in 0..3 {
                let n = (j - 1) * 4 + k;
                mesh.add_triangle(n, n + 1, n + 4);
                mesh.add_triangle(n + 4, n + 1, n + 5);
            }
        }
    }
    p.add(Shape::mesh(mesh));
    arc(
        0.,
        PI,
        palette::mix_color(tp.surface_2, tp.accent_highlight, 0.71, 174),
    );
    let moving = orbit(2.72 - progress * 2.37);
    soft_spot(
        p,
        moving,
        vec2(11., 11.),
        palette::mix_color(tp.accent_primary, tp.surface_3, 0.34, 167),
    );
    ray(p, moving, 6., tp.text_primary);
    ray(p, xy(0.19, -0.22), 6.6, tp.accent_highlight);
    ray(p, xy(0.47, -0.47), 2.6, tp.accent_warm);
    ray(p, xy(-1.61, -0.72), 3.1, tp.accent_highlight);
    for j in 0..19 {
        let theta = j as f32 * 2.4;
        let q = xy(
            (1.43 + (j % 5) as f32 * 0.21) * theta.cos(),
            1.28 * theta.sin(),
        );
        p.circle_filled(
            q,
            if j % 5 == 0 { 0.99 } else { 0.55 },
            palette::mix_color(tp.bg_deep, tp.accent_secondary, 0.77, 210),
        );
    }
}

/// Four faceted wings, drawn in the local ink of the active surface.
/// Only a reveal or a focus change folds the wings. There is no idle loop.
fn butterfly(p: &Painter, at: Pos2, span: f32, open: f32, tp: &ThemePalette) {
    let mut mesh = egui::epaint::Mesh::default();
    for sign in [-1., 1.] {
        let wing = |x: f32, y: f32| {
            let dx = (0.68 + open * 0.32) * x * sign;
            at + vec2(dx * 0.951 + y * 0.309, y * 0.951 - dx * 0.309) * span
        };
        for points in [
            [
                (0.01, 0.06),
                (0.24, -0.52),
                (0.96, -0.92),
                (0.87, -0.26),
                (0.52, 0.045),
            ],
            [
                (0.01, 0.06),
                (0.49, 0.08),
                (0.7, 0.34),
                (0.32, 0.73),
                (0.16, 0.39),
            ],
        ] {
            let n = mesh.vertices.len() as u32;
            let inks = [
                tp.text_primary,
                tp.accent_secondary,
                tp.accent_highlight,
                palette::mix_color(tp.surface_1, tp.accent_secondary, 0.53, 220),
                tp.accent_secondary,
            ];
            for ((x, y), ink) in points.into_iter().zip(inks) {
                mesh.colored_vertex(wing(x, y), ink);
            }
            for i in 1..4 {
                mesh.add_triangle(n, n + i, n + i + 1);
            }
        }
        let vein = palette::with_alpha(tp.text_primary, 152);
        p.line_segment(
            [wing(0., 0.), wing(0.24, -0.49)],
            Stroke::new(0.88_f32, vein),
        );
        p.line_segment(
            [wing(0., 0.), wing(0.21, -0.65)],
            Stroke::new(0.74_f32, vein),
        );
    }
    p.add(Shape::mesh(mesh));
    p.circle_filled(at, span * 0.07, tp.text_primary);
}

fn focus(ui: &mut Ui, r: Rect, id: &'static str, title: &str) -> (egui::Response, f32) {
    let response = ui
        .interact(r, ui.id().with(id), Sense::click())
        .on_hover_cursor(egui::CursorIcon::PointingHand);
    response.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, title));
    let hovered = response.hovered() || response.has_focus();
    let t = crate::ui_motion::animate_bool(ui.ctx(), response.id.with("rim"), hovered, 0.145);
    (response, t)
}

/// Only measured values are rendered. The progress line saturates at the
/// edge, while the text can still show pressure above 100 percent.
fn measured_pct(value: Option<f32>) -> Option<f32> {
    value.filter(|v| v.is_finite() && *v >= 0.)
}

fn draw_reading(p: &Painter, origin: Pos2, width: f32, tp: &ThemePalette,
                label: &str, reading: Option<f32>, tint: Color32) {
    if width < 80. { return; }
    let value = measured_pct(reading);
    let text = value.map(|v| format!("{v:.0}%")).unwrap_or_else(|| "—".into());
    p.text(origin, Align2::LEFT_CENTER, label, FontId::proportional(11.8), tp.text_secondary);
    p.text(origin + vec2(width, 0.), Align2::RIGHT_CENTER, text, FontId::monospace(12.), tp.text_primary);
    let start = origin + vec2(0., 12.);
    p.line_segment([start, start + vec2(width, 0.)], Stroke::new(2.0_f32, palette::with_alpha(tp.hairline, 160)));
    // 终末地微刻度标尺（0% / 25% / 50% / 75% / 100%）
    let tick_col = palette::with_alpha(tp.accent_primary, 86);
    for q in [0.0_f32, 0.25, 0.5, 0.75, 1.0] {
        let tx = start.x + width * q;
        let th = if q == 0.0 || q == 0.5 || q == 1.0 { 3.5 } else { 2.0 };
        p.line_segment([pos2(tx, start.y - th), pos2(tx, start.y + th)], Stroke::new(0.8_f32, tick_col));
    }
    if let Some(v) = value {
        let end = start + vec2(width * (v * 0.01).clamp(0., 1.), 0.);
        if v > 0. { p.line_segment([start, end], Stroke::new(2.0_f32, tint)); }
        p.circle_filled(end, 2.5, tint);
        p.circle_stroke(end, 4.2, Stroke::new(0.75_f32, palette::with_alpha(tint, 110)));
    }
}

#[cfg(test)]
#[test]
fn ion_percentages_keep_unknown_zero_and_overflow_distinct() {
    assert_eq!(measured_pct(None), None);
    assert_eq!(measured_pct(Some(f32::NAN)), None);
    assert_eq!(measured_pct(Some(-1.)), None);
    assert_eq!(measured_pct(Some(0.)), Some(0.));
    assert_eq!(measured_pct(Some(118.)), Some(118.));
}

/// The orbit is the music signature. Diagnostics are a separate, labelled target.
/// Keep artist, horizon and primary text on independent layers.
pub fn stage_deck(
    ui: &mut Ui,
    p: &Painter,
    bounds: Rect,
    tp: &ThemePalette,
    ctx: &crate::live2d::StageTelemetryContext<'_>,
) -> (Option<crate::live2d::StageDeckAction>, bool) {
    use crate::live2d::{StageDeckAction as Action, StageDeckTabTarget as Tab};
    let w = bounds.width().min(428.);
    let left = bounds.left() + 5.;
    let h = bounds.height();
    let small = h < 405.;
    let unit = if small { 0.84 } else { 1. };
    let y = bounds.top() + ((h - 369.) * 0.25).clamp(1., 77.);
    let at = |x: f32, dy: f32| pos2(left + x, y + dy * unit);
    let enter = rise(ui);
    let bold = theme::bold_family_for(ui.ctx());
    let signature = Rect::from_min_size(at(0., -2.), vec2(111., 26.));
    crate::ui_kit::paint_ion_signature(ui, signature, "ion_stage_deck");
    let eyebrow = if w >= 360. {
        "A G E N T S O U L  /  I O N · S T A R - T I D E"
    } else {
        "A G E N T S O U L  /  I O N"
    };
    p.text(
        at(128., 12.),
        Align2::LEFT_CENTER,
        eyebrow,
        FontId::monospace(11.4),
        tp.accent_highlight,
    );
    // 终末地工业黄精密菱形光学定位点
    let tag_mark = at(120., 12.);
    p.add(Shape::convex_polygon(
        vec![
            tag_mark + vec2(0., -3.0),
            tag_mark + vec2(3.0, 0.),
            tag_mark + vec2(0., 3.0),
            tag_mark + vec2(-3.0, 0.),
        ],
        Color32::from_rgb(0xFF, 0xE1, 0x00),
        Stroke::NONE,
    ));
    let title_size = (w * 0.14).min(54.) * unit;
    let title_at = at(0., 66. + 5. * (1. - enter));
    let title = p.text(
        title_at,
        Align2::LEFT_CENTER,
        "月蝶星潮",
        FontId::new(title_size, bold.clone()),
        tp.text_primary,
    );
    let subtitle = if ctx.active_session_title.is_some() {
        "接着上一次对话，往前走。"
    } else {
        "让 AI 记得下一步。"
    };
    p.text(
        at(3., 113.),
        Align2::LEFT_CENTER,
        subtitle,
        FontId::proportional(15.),
        tp.text_secondary,
    );

    let action_rect = Rect::from_min_size(at(0., 147.), vec2(146., 43. * unit));
    let label = if ctx.active_session_title.is_some() {
        "继续对话"
    } else {
        "开始对话"
    };
    let (talk, t) = focus(ui, action_rect, "ion_stage_chat", label);
    let ink = key(
        p,
        action_rect,
        tp.accent_primary,
        t,
        talk.is_pointer_button_down_on(),
    );
    p.text(
        action_rect.left_center() + vec2(19., 0.),
        Align2::LEFT_CENTER,
        label,
        FontId::new(15., bold.clone()),
        ink,
    );
    paint_icon(
        p,
        action_rect.right_center() - vec2(23., 0.),
        16.,
        IconKind::ChevronRight,
        ink,
        0.,
    );
    if talk.has_focus() {
        p.rect_stroke(
            action_rect.expand(3.),
            CornerRadius::same(18),
            Stroke::new(1.5_f32, tp.text_primary),
            StrokeKind::Outside,
        );
    }
    let travel = if active_motion_mode() == MotionMode::Full {
        enter + t * 0.08
    } else {
        1.
    };
    let mark = pos2(title.right() + 35., title.center().y - 16.) + vec2(-9., 12.) * (1. - travel);
    soft_spot(
        p,
        mark,
        vec2(39., 35.),
        palette::mix_color(tp.surface_1, tp.accent_secondary, 0.41, 181),
    );
    butterfly(p, mark, 21. * unit, travel, tp);
    ray(p, mark + vec2(22., -19.), 4., tp.accent_highlight);
    ray(p, mark + vec2(25., 4.), 2.5, tp.accent_warm);
    let core = Rect::from_min_size(at(160., 147.), vec2((w - 160.).clamp(1., 165.), 43. * unit));
    let (diag, d) = focus(ui, core, "ion_stage_core", "查看内核诊断");
    let col = if ctx.core_online {
        tp.semantic_ok
    } else {
        tp.semantic_warn
    };
    let status = match (ctx.core_online, ctx.latency_ms) {
        (true, Some(ms)) => format!("在线  ·  {ms} ms"),
        (true, None) => "本机在线".into(),
        _ => "本机离线".into(),
    };
    p.rect_filled(
        core,
        CornerRadius::same(16),
        palette::mix_color(tp.bg_void, col, 0.045 + 0.08 * d, 193),
    );
    p.rect_stroke(
        core,
        CornerRadius::same(16),
        Stroke::new(0.9_f32, palette::with_alpha(col, (69. + 142. * d) as u8)),
        StrokeKind::Inside,
    );
    p.circle_filled(core.left_center() + vec2(16., 0.), 3.3, col);
    p.text(
        core.left_center() + vec2(27., 0.),
        Align2::LEFT_CENTER,
        status,
        FontId::proportional(12.),
        tp.text_primary,
    );
    let recall = Rect::from_min_size(at(0., 216.), vec2(w, if small { 94. } else { 108. }));
    let (echo, e) = focus(ui, recall, "ion_stage_echo", "打开 ECHO 记忆中枢");
    let mut style = SdfSurfaceStyle::from_theme(
        tp,
        Some(20.),
        Some(tp.bg_glass_strong),
        Some(tp.accent_secondary),
        None,
        true,
        None,
    );
    style.border_color = palette::with_alpha(tp.accent_primary, (96. + 132. * e) as u8);
    style.border_color_alt = palette::with_alpha(tp.accent_secondary, 138);
    style.dual_rail_glow = 0.14 + 0.18 * e;
    style.shadow_blur = 14.;
    if active(tp) {
        style = style.with_outer_l1_glass(tp);
        let optics_live = style.blur_layer != soul_gfx::BlurSourceLayer::None
            && !theme::is_low_power_lite_mode()
            && !is_focus_solid_canvas(theme::active_ion_window_mode())
            && active_motion_mode() != MotionMode::Off;
        if optics_live {
            style.caustic_gain = 0.65;
            style.ion_tactical_ticks = 0.75;
            let t_raw = ui.input(|i| i.time as f32);
            style.anim_time = match active_motion_mode() {
                MotionMode::Full => t_raw,
                MotionMode::Reduced => t_raw * 0.22,
                MotionMode::Off => 0.0,
            };
        }
    }
    soul_gfx::paint_sdf_surface(p, recall, &style);
    let anchor = recall.left_top() + vec2(20., 21.);
    paint_icon(
        p,
        anchor + vec2(5., 1.),
        15.,
        IconKind::SearchEcho,
        tp.accent_primary,
        0.,
    );
    p.text(
        anchor + vec2(23., 0.),
        Align2::LEFT_CENTER,
        "ECHO  ·  记忆中枢",
        FontId::new(13., bold),
        tp.accent_highlight,
    );
    paint_icon(
        p,
        recall.right_top() + vec2(-22., 22.),
        14.,
        IconKind::ChevronRight,
        tp.accent_secondary,
        0.,
    );
    let caption = ctx
        .latest_note_preview
        .or(ctx.hmm_top_title)
        .filter(|q| !q.trim().is_empty())
        .map(|q| {
            q.lines()
                .next()
                .unwrap_or_default()
                .chars()
                .take(60)
                .collect::<String>()
        })
        .unwrap_or_else(|| "输入一句话，找回当时的原文。".into());
    let max = ((w - 44.) / 13.5) as usize;
    let snippet = if caption.chars().count() > max {
        format!(
            "{}…",
            caption
                .chars()
                .take(max.saturating_sub(1))
                .collect::<String>()
        )
    } else {
        caption
    };
    let cp = p.with_clip_rect(recall.shrink(3.));
    cp.text(
        anchor + vec2(0., if small { 25. } else { 30. }),
        Align2::LEFT_CENTER,
        snippet,
        FontId::proportional(13.5),
        tp.text_primary,
    );
    let details = if ctx.memory_entries > 0 {
        format!(
            "{} 段会话   ·   {} 条墨录",
            ctx.session_count, ctx.memory_entries
        )
    } else if ctx.session_count > 0 {
        format!("{} 段会话   ·   检索原文", ctx.session_count)
    } else {
        "搜索记忆   /   核对出处".into()
    };
    cp.text(
        recall.left_bottom() + vec2(20., -20.),
        Align2::LEFT_CENTER,
        details,
        FontId::proportional(11.7),
        tp.text_secondary,
    );
    // The two readings sit outside the memory card, never over the portrait.
    // No animation loop or extra network polling on the welcome surface.
    let data_y = recall.bottom() + 25.;
    if data_y + 16. < bounds.bottom() && w >= 250. {
        let slot = (w - 36.) * 0.5;
        let level = match measured_pct(ctx.watermark_pct) {
            Some(v) if v >= 100. => tp.semantic_err,
            Some(v) if v >= 85. => tp.semantic_warn,
            _ => tp.accent_primary,
        };
        draw_reading(p, pos2(left + 5., data_y), slot, tp, "上下文", ctx.watermark_pct, level);
        draw_reading(p, pos2(left + w - 5. - slot, data_y), slot, tp, "缓存命中", ctx.cache_hit_pct, tp.accent_secondary);
    }
    let tele_y = data_y + 34.;
    if active(tp) && tele_y + 38. < bounds.bottom() && w >= 240. {
        paint_ion_telemetry_strip(p, pos2(left, tele_y), w, tp);
    }
    if echo.has_focus() || diag.has_focus() {
        let selected = if echo.has_focus() { recall } else { core };
        p.rect_stroke(selected.expand(2.), CornerRadius::same(18),
            Stroke::new(1.5_f32, tp.text_primary), StrokeKind::Outside);
    }
    let action = if talk.clicked() {
        Some(Action::GoTab(Tab::Chat))
    } else if diag.on_hover_text("查看本机状态与内核诊断").clicked() {
        Some(Action::OpenKernelDiag)
    } else if echo.clicked() {
        Some(Action::GoTab(Tab::Echo))
    } else {
        None
    };
    (action, action.is_some())
}

fn rise(ui: &Ui) -> f32 {
    let mode = active_motion_mode();
    if mode == MotionMode::Off {
        return 1.0;
    }
    let dur = if mode == MotionMode::Reduced {
        crate::ui_motion::REDUCED_FADE_SEC
    } else {
        crate::ui_motion::ION_CONCURRENT_CAP_SEC
    };
    let now_wall = std::time::Instant::now();
    let now_input = ui.input(|i| i.time);
    let id = ui.make_persistent_id("ion_first_arrival");
    let (start_wall, start_input) = ui.data_mut(|d| {
        *d.get_temp_mut_or_insert_with::<(std::time::Instant, f64)>(id, || (now_wall, now_input))
    });
    let wall_elapsed = now_wall.saturating_duration_since(start_wall).as_secs_f32();
    let input_elapsed = if now_input.is_finite() && start_input.is_finite() {
        (now_input - start_input).max(0.0) as f32
    } else {
        0.0
    };
    let elapsed = wall_elapsed.max(input_elapsed);
    if elapsed >= dur {
        return 1.0;
    }
    crate::frame_scheduler::request_repaint_after_if_visible(
        ui.ctx(),
        crate::frame_scheduler::TARGET_FRAME_PERIOD,
    );
    let linear = (elapsed / dur).clamp(0.0, 1.0);
    if mode == MotionMode::Reduced {
        linear
    } else {
        crate::ui_motion::cubic_ion_ease(linear)
    }
}

/// ION v6.5 首页 45° 切角战术玻璃建议片（对齐 Endfield × Star-Tide 协议，含编号徽章与顶部黄刻线）。
fn suggestion_pill(
    ui: &mut Ui,
    entry: (IconKind, &str, &str, &str, Color32),
    n: usize,
) -> bool {
    let (kind, title, detail, prompt, ink) = entry;
    let tp = active_palette();
    let scale = theme::font_scale();
    let label_font = FontId::proportional(theme::scaled_px(12.6));
    let galley = ui
        .painter()
        .layout_no_wrap(title.to_owned(), label_font, tp.text_primary);
    let pill_h = (36.0 * scale.clamp(0.95, 1.18)).round();
    let pill_w = (galley.size().x + 70.0).clamp(132.0, 256.0).ceil();
    let (hit, resp) = ui.allocate_exact_size(vec2(pill_w, pill_h), Sense::click());
    let focused = resp.hovered() || resp.has_focus();
    let pressed = resp.is_pointer_button_down_on();
    let hover =
        crate::ui_motion::animate_bool(ui.ctx(), resp.id.with("ion_pill_focus"), focused, 0.12);
    let rect = if pressed && active_motion_mode() == MotionMode::Full {
        hit.shrink2(vec2(hit.width() * 0.009, hit.height() * 0.009))
    } else {
        hit
    };
    let p = ui.painter();
    let base_fill = if tp.is_light {
        palette::mix_color(tp.surface_1, ink, 0.04 + 0.08 * hover, 224)
    } else {
        palette::mix_color(
            Color32::from_rgba_unmultiplied(8, 22, 42, 166),
            ink,
            0.05 + 0.13 * hover,
            (166.0 + 48.0 * hover) as u8,
        )
    };
    let border_col = if tp.is_light {
        palette::mix_color(tp.hairline, ink, 0.25 + 0.45 * hover, (118.0 + 96.0 * hover) as u8)
    } else {
        palette::mix_color(
            palette::with_alpha(tp.accent_primary, 118),
            ink,
            0.22 + 0.52 * hover,
            (118.0 + 108.0 * hover) as u8,
        )
    };
    let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
        rect,
        soul_gfx::ClipShape::Chamfer45 {
            corners: [8.0, 2.0, 8.0, 2.0],
        },
    );
    let eff_border = if hover > 0.08 && !tp.is_light {
        palette::mix_color(border_col, ION_TACTICAL_YELLOW, 0.35 * hover, (124.0 + 112.0 * hover) as u8)
    } else {
        border_col
    };
    p.add(Shape::convex_polygon(pts, base_fill, Stroke::new(1.0_f32, eff_border)));
    let tick_col = if tp.is_light {
        Color32::from_rgb(0x9C, 0x7A, 0x00)
    } else {
        ION_TACTICAL_YELLOW
    };
    p.line_segment(
        [rect.left_top() + vec2(0.0, 7.5), rect.left_top() + vec2(7.5, 0.0)],
        Stroke::new(1.8_f32, tick_col),
    );
    let code_rect = Rect::from_center_size(pos2(rect.left() + 18.0, rect.center().y), vec2(20.0, 16.0));
    p.rect_stroke(
        code_rect,
        CornerRadius::same(2),
        Stroke::new(0.85_f32, palette::with_alpha(if hover > 0.2 { tick_col } else { ink }, 170)),
        StrokeKind::Inside,
    );
    p.text(
        code_rect.center(),
        Align2::CENTER_CENTER,
        format!("{:02}", n + 1),
        FontId::monospace(11.0),
        if hover > 0.2 { tick_col } else { ink },
    );
    paint_icon(
        p,
        pos2(rect.left() + 39.0, rect.center().y),
        13.5,
        kind,
        palette::mix_color(ink, tp.text_primary, 0.20 * hover, 255),
        0.0,
    );
    p.galley(
        pos2(
            rect.left() + 52.0,
            rect.center().y - galley.size().y * 0.5 - 0.5,
        ),
        galley,
        tp.text_primary,
    );
    resp.widget_info(|| {
        egui::WidgetInfo::labeled(
            egui::WidgetType::Button,
            true,
            format!("{} {}", n + 1, title),
        )
    });
    resp.on_hover_cursor(egui::CursorIcon::PointingHand)
        .on_hover_text(format!("{detail} · {prompt}"))
        .clicked()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WelcomeAction {
    Recall,
    Diagnostics,
    Plan,
}
const WELCOME_ACTIONS: [WelcomeAction; 3] = [
    WelcomeAction::Recall,
    WelcomeAction::Diagnostics,
    WelcomeAction::Plan,
];

/// ION v2.0 首页左安全区诗意问候 + 3 枚轻圆角建议丸（右侧完整让出 58% 主角/海景画布）。
pub fn welcome(
    ui: &mut Ui,
    max_w: f32,
    max_h: f32,
    sessions: Option<u64>,
) -> Option<WelcomeAction> {
    let tp = active_palette();
    let w = ui.available_width().min(max_w).min(640.0).max(1.0);
    let scale = theme::font_scale();
    let shallow = max_h < 340.0 * scale.max(1.0);
    let intro = rise(ui);
    let top_gap = if shallow {
        16.0
    } else {
        (max_h * 0.14).clamp(28.0, 96.0)
    };
    ui.add_space(top_gap);

    let header_h = if shallow { 92.0 } else if w < 322.0 { 136.0 } else { 118.0 };
    let (hero, _) = ui.allocate_exact_size(vec2(w, header_h), Sense::hover());
    let p = ui.painter().with_clip_rect(hero.expand(4.0));
    let x = hero.left() + 4.0;
    let y = hero.top() + (1.0 - intro) * 6.0;

    p.text(
        pos2(x, y + 6.0),
        Align2::LEFT_CENTER,
        "I O N   /   A G E N T S O U L",
        FontId::monospace(theme::scaled_px(12.0)),
        palette::with_alpha(tp.accent_primary, 210),
    );
    let greet_px = ((w * 0.068).clamp(28.0, 40.0) * scale.min(1.12)).min(((w - 8.) / 8.2).max(1.));
    if w > 292.0 {
        let start = pos2(x + 222., y + 6.);
        let end = pos2(hero.right() - 9., y + 6.);
        let arrived = if active_motion_mode() == MotionMode::Full { intro } else { 1. };
        let head = start + (end - start) * arrived;
        p.line_segment([start, head], Stroke::new(0.95_f32, palette::with_alpha(tp.accent_secondary, 148)));
        // 终末地微光学基准刻度
        let mid_tick = start + (end - start) * 0.5;
        if (head.x - start.x) > (mid_tick.x - start.x) {
            p.line_segment(
                [mid_tick + vec2(0., -3.0), mid_tick + vec2(0., 3.0)],
                Stroke::new(0.85_f32, palette::with_alpha(Color32::from_rgb(0xFF, 0xE1, 0x00), 175)),
            );
        }
        ray(&p, head, 3.6, tp.accent_primary);
    }
    p.text(
        pos2(x, y + if shallow { 42.0 } else { 54.0 }),
        Align2::LEFT_CENTER,
        "想从哪里接着聊？",
        FontId::new(greet_px, theme::serif_family_for(ui.ctx())),
        tp.text_primary,
    );
    let note = match sessions {
        Some(0) => "开启一段新对话，或从一条记忆出发。".to_owned(),
        Some(n) => format!("{n} 段会话  ·  沿着原话，接回上一次的思路。"),
        None => "正在连接本机服务…".to_owned(),
    };
    let galley = p.layout(
        note,
        FontId::proportional(theme::scaled_px(13.0)),
        tp.text_secondary,
        (w - 8.0).max(1.0),
    );
    p.galley(
        pos2(x, y + if shallow { 68.0 } else { 88.0 }),
        galley,
        tp.text_secondary,
    );

    ui.add_space(if shallow { 10.0 } else { 16.0 });

    let entries = [
        (
            IconKind::SearchEcho,
            "找回记忆",
            "核对原话和来源",
            "打开 ECHO 记忆观测台",
            tp.accent_primary,
        ),
        (
            IconKind::VitalPulse,
            "检查状态",
            "查看连接与记忆",
            "查看本机连接、宿主和内核状态",
            tp.accent_secondary,
        ),
        (
            IconKind::InkLedger,
            "今日待办",
            "起草今日计划",
            "填入问题，可以修改后再发送",
            tp.accent_warm,
        ),
    ];
    let mut chosen = None;
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing = vec2(10.0, 8.0);
        for (i, item) in entries.into_iter().enumerate() {
            if suggestion_pill(ui, item, i) {
                chosen = Some(WELCOME_ACTIONS[i]);
            }
        }
    });
    ui.add_space(if shallow { 8.0 } else { 14.0 });
    chosen
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn optics_reset_preserves_gallery_selection_and_light_mode() {
        let before = IonOpticsConfig { wallpaper_index: 5, active_pack: IonWallpaperPack::P3r,
            light_mode: true, slow_mo: true, ior: 1.2, ..IonOpticsConfig::default() };
        let reset = before.reset_optics();
        assert_eq!(reset.wallpaper_index, 5);
        assert_eq!(reset.active_pack, before.active_pack);
        assert!(reset.light_mode);
        assert_eq!(reset.ior, IonOpticsConfig::default().ior);
        assert!(!reset.slow_mo);
    }

    #[test]
    fn optics_grid_stays_within_the_parent_at_narrow_and_desktop_widths() {
        let _lock = crate::theme::TEST_GLOBAL_THEME_LOCK.lock().unwrap_or_else(|e| e.into_inner());
        let tp = ThemeId::IonTide.palette();
        for width in [292.0, 368.0, 762.0, 1280.0] {
            let ctx = egui::Context::default();
            crate::theme::install_cjk_fonts(&ctx);
            crate::theme::apply_theme_for(&ctx,ThemeId::IonTide);
            for _ in 0..2 {
                let input = egui::RawInput {
                    screen_rect: Some(Rect::from_min_size(pos2(0.,0.),vec2(width,1320.))),
                    ..Default::default()
                };
                let _ = ctx.run(input,|ctx|{
                    egui::CentralPanel::default().show(ctx,|ui|{
                        let right=ui.max_rect().right();
                        let _=render_ion_optics_control_panel(ui,&tp,width<400.0);
                        assert!(ui.min_rect().right()<=right+1.0,"optics overflow {} -> {} (limit {})",width,ui.min_rect().right(),right);
                    });
                });
            }
        }
    }

    #[test]
    fn narrow_and_wide_stage_scenery_are_separate_from_the_actor() {
        let wide = include_bytes!("../assets/v22/themes/agentsoul-ion/stage-sea-wide.webp");
        let tall = include_bytes!("../assets/v22/themes/agentsoul-ion/stage-sea-portrait.webp");
        let avatar = include_bytes!("../assets/v22/themes/agentsoul-ion/stage-mascot.webp");
        for (raw, landscape) in [(wide.as_slice(), true), (tall.as_slice(), false)] {
            let pic = image::load_from_memory(raw).expect("embedded stage image");
            assert_eq!(pic.width() > pic.height(), landscape);
            assert!(pic.width().min(pic.height()) >= 680);
            assert_ne!(raw, avatar.as_slice());
        }
        let cutout = image::load_from_memory(avatar).expect("stage actor");
        assert!(cutout.color().has_alpha());
    }

    #[test]
    fn stage_controls_and_welcome_hit_areas_stay_on_their_surface() {
        let ctx = egui::Context::default();
        let tp = ThemeId::IonTide.palette();
        let telem = crate::live2d::StageTelemetryContext::default();
        for (w, h) in [(310., 312.), (381., 404.), (510., 532.)] {
            let screen = Rect::from_min_size(pos2(0., 0.), vec2(w + 40., h + 60.));
            let _ = ctx.run(
                egui::RawInput {
                    screen_rect: Some(screen),
                    ..Default::default()
                },
                |ctx| {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        let p = ui.painter().clone();
                        let bounds = Rect::from_min_size(pos2(12., 20.), vec2(w, h));
                        let (action, consumed) = stage_deck(ui, &p, bounds, &tp, &telem);
                        assert!(!consumed && action.is_none());
                    });
                },
            );
        }
    }

    #[test]
    fn ion_gallery_catalog_and_wrapping_work_cleanly() {
        assert_eq!(ION_WALLPAPER_GALLERY.len(), 8);
        let mut cfg = IonOpticsConfig::default();
        cfg.wallpaper_index = 99;
        assert_eq!(cfg.sanitized().wallpaper_index, 7);

        let legacy: IonOpticsConfig = serde_json::from_str(
            r#"{"mode":"overdrive","ior":1.5,"dispersion":0.09,"caustic":1.0,"viscosity":0.06,"panelWarpPx":32,"starFlowGain":1.3}"#,
        )
        .expect("legacy IonOpticsConfig without wallpaperIndex");
        assert_eq!(legacy.wallpaper_index, 0);
        assert!(!legacy.slow_mo);
        assert_eq!(legacy.active_pack, IonWallpaperPack::Ion8);
        assert_eq!(IonOpticsMode::ALL.len(), 5);
        assert_eq!(IonOpticsMode::default(), IonOpticsMode::Butterfly);

        let prev = active_ion_optics_config();
        let _ = select_ion_gallery(0, [0.5, 0.5]);
        assert_eq!(step_ion_gallery(-1, [0.5, 0.5]), 7);
        assert_eq!(step_ion_gallery(1, [0.5, 0.5]), 0);
        set_active_ion_optics_config(prev);
    }
}
