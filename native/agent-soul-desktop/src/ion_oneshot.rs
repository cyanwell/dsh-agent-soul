//! ION Star-Tide v6.3 · One-Shot Abyssal Depth OS (`ion_oneshot.rs`)
//!
//! Full native remapping of AgentSoul Desktop's complete UI hierarchy into 5 continuous
//! Z-axis depth layers (`0m / -120m / -480m / -800m / -1200m`) with zero background dimming:
//! - `0m  · 净海`: Pure 4K wallpaper + quick droplet composer | Live2D Stage | System Vitals
//! - `-120m · 对话`: Full native streaming Chat Workspace + magnetic ECHO/Gallery satellites + GL3.3 crystal meniscus bridge
//! - `-480m · 记忆`: Interactive constellation overview | ECHO Hub (8 subtabs) | Cognitive | DejaVu
//! - `-800m · 工坊`: Complete Tools domain (Automation / Collaboration / Extensions / Governance)
//! - `-1200m · 核芯`: ION optics & extensible gallery (ION 01-08 / P3R / Custom) + all 7 Settings tabs
//!
//! Driven by interruptible second-order springs, 3 concurrent pressurized lens rings,
//! 12 retargetable Smooth-Min morph droplets, dual-texture spherical prism wallpaper waves,
//! and `0.35×` slow-motion inspection.

use crate::app::chrome_widgets::render_classic_window_controls;
use crate::ion::{
    self, active_ion_optics_config, set_active_ion_optics_config, IonDepth, IonOpticsMode,
    IonWallpaperPack, ION_TACTICAL_INK, ION_TACTICAL_YELLOW, ION_WALLPAPER_GALLERY,
};
use crate::panels::{render_cognitive_panel_with_actions, render_dejavu_panel, render_echo_panel, render_vital_panel_with_state};
use crate::settings_panel::{self, render_settings_panel_with_addons, SettingsSubTab};
use crate::soul_gfx::{self, ClipShape, SdfSurfaceStyle};
use crate::theme::{self, active_palette, active_theme, palette, ThemeId, ThemePalette};
use crate::theme_center::{ThemeCenterAssets, ThemeCenterTab};
use crate::ui_assets::compute_cover_uv;
use crate::workspace::{render_chat_panel_with_companion, ChatCompanionContext};
use crate::{
    paint_four_star_vec, render_live2d_stage_v24, sync_v452_cross_module_links, AgentSoulApp,
    EchoSubTab, Live2DAction, MemoryViewTab,
    StageDeckAction, StageDeckTabTarget, StageSubTab, StageTelemetryContext,
    ToolsSubSection, WorkspaceTab,
};
use egui::{
    pos2, vec2, Align, Align2, Color32, CornerRadius, CursorIcon, FontId, Frame, Id, Key, Margin,
    Order, Painter, Pos2, Rect, ScrollArea, Sense, Shape, Stroke, StrokeKind, TextureId, Ui,
    ViewportCommand,
};
use serde::{Deserialize, Serialize};
use std::f32::consts::TAU;
use std::path::{Path, PathBuf};
use std::sync::mpsc;
use std::time::{Duration, Instant};

pub const CUSTOM_WALLPAPERS_FILE: &str = "ion_custom_wallpapers.json";
const MAX_CUSTOM_WALLPAPER_BYTES: u64 = 32 * 1024 * 1024;
const FILE_PICKER_TIMEOUT_SECS: u64 = 180;
const DEPTH_COUNT: usize = 5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IonSurfaceView {
    #[default]
    PureSea,
    Live2D,
    Vital,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IonMemoryView {
    #[default]
    Constellation,
    EchoHub,
    Cognitive,
    DejaVu,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum IonCoreView {
    OpticsAndGallery,
    Settings(SettingsSubTab),
}

impl Default for IonCoreView {
    fn default() -> Self {
        Self::OpticsAndGallery
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct IonCustomWallpaper {
    pub code: String,
    pub title: String,
    pub path: String,
    pub accent_rgb: [u8; 3],
}

#[derive(Debug, Clone, Copy)]
pub struct IonDiveRing {
    pub x: f32,
    pub y: f32,
    pub rad: f32,
    pub vel: f32,
    pub str_val: f32,
    pub dir: f32,
    pub active: bool,
    pub age: f32,
}

impl Default for IonDiveRing {
    fn default() -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            rad: 0.0,
            vel: 0.0,
            str_val: 0.0,
            dir: 1.0,
            active: false,
            age: 99.0,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IonMorphOrb {
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub r: f32,
    pub tint: f32,
}

impl Default for IonMorphOrb {
    fn default() -> Self {
        Self {
            x: -0.32,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            r: 0.036,
            tint: 0.5,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct IonWpWave {
    pub x: f32,
    pub y: f32,
    pub rad: f32,
    pub str_val: f32,
    pub active: bool,
}

impl Default for IonWpWave {
    fn default() -> Self {
        Self {
            x: 0.65,
            y: 0.06,
            rad: 0.0,
            str_val: 0.0,
            active: false,
        }
    }
}

pub struct IonOneShotState {
    pub depth: IonDepth,
    pub depth_z: f32,
    pub dim_now: f32,
    pub drop_now: f32,
    /// Per-layer second-order interruptible springs: `(z_offset, velocity)`.
    pub layer_springs: [(f32, f32); DEPTH_COUNT],
    pub last_wheel_t: f32,
    pub shader_time: f32,
    pub dive_rings: [IonDiveRing; soul_gfx::ION_MAX_DIVE_RINGS],
    pub morph_orbs: [IonMorphOrb; soul_gfx::ION_MAX_MORPH_ORBS],
    pub morph_alpha: f32,
    pub morph_timer: f32,
    pub wp_wave: IonWpWave,
    pub cur_wp_tex: Option<TextureId>,
    pub cur_wp_cover_uv: [f32; 4],
    pub prev_wp_tex: Option<TextureId>,
    pub prev_wp_cover_uv: [f32; 4],
    pub flight_active: bool,
    pub flight_t: f32,
    pub flight_from: Pos2,
    pub flight_to: Pos2,
    pub echo_sat_visible: bool,
    pub gal_sat_visible: bool,
    pub echo_sat_pos: Option<Pos2>,
    pub gal_sat_pos: Option<Pos2>,
    pub bridge_seg: [f32; 4],
    pub bridge_meta: [f32; 2],
    pub l0_draft: String,
    pub surface_view: IonSurfaceView,
    pub memory_view: IonMemoryView,
    pub workshop_sec: ToolsSubSection,
    pub core_view: IonCoreView,
    pub chat_expanded: bool,
    pub custom_wallpapers: Vec<IonCustomWallpaper>,
    pub custom_loaded: bool,
    pub active_p3r_idx: usize,
    pub active_custom_idx: usize,
    pub file_picker_rx: Option<mpsc::Receiver<Vec<PathBuf>>>,
    pub file_picker_started: Option<Instant>,
    pub last_visuals: Option<(u64, bool)>,
}

impl Default for IonOneShotState {
    fn default() -> Self {
        let mut springs = [(0.0_f32, 0.0_f32); DEPTH_COUNT];
        for (i, slot) in springs.iter_mut().enumerate() {
            *slot = ((i as f32).clamp(-1.2, 1.2), 0.0);
        }
        Self {
            depth: IonDepth::Surface,
            depth_z: 0.0,
            dim_now: IonDepth::Surface.dim_bg(),
            drop_now: IonDepth::Surface.drop_gain(),
            layer_springs: springs,
            last_wheel_t: -10.0,
            shader_time: 0.0,
            dive_rings: [IonDiveRing::default(); soul_gfx::ION_MAX_DIVE_RINGS],
            morph_orbs: [IonMorphOrb::default(); soul_gfx::ION_MAX_MORPH_ORBS],
            morph_alpha: 0.0,
            morph_timer: 0.0,
            wp_wave: IonWpWave::default(),
            cur_wp_tex: None,
            cur_wp_cover_uv: [0.0, 0.0, 1.0, 1.0],
            prev_wp_tex: None,
            prev_wp_cover_uv: [0.0, 0.0, 1.0, 1.0],
            flight_active: false,
            flight_t: 0.0,
            flight_from: pos2(480.0, 720.0),
            flight_to: pos2(320.0, 420.0),
            echo_sat_visible: true,
            gal_sat_visible: false,
            echo_sat_pos: None,
            gal_sat_pos: None,
            bridge_seg: [0.0; 4],
            bridge_meta: [0.0, 0.016],
            l0_draft: String::new(),
            surface_view: IonSurfaceView::PureSea,
            memory_view: IonMemoryView::Constellation,
            workshop_sec: ToolsSubSection::Automation,
            core_view: IonCoreView::OpticsAndGallery,
            chat_expanded: false,
            custom_wallpapers: Vec::new(),
            custom_loaded: false,
            active_p3r_idx: 0,
            active_custom_idx: 0,
            file_picker_rx: None,
            file_picker_started: None,
            last_visuals: None,
        }
    }
}

pub fn to_aspect(pos: Pos2, screen: Rect) -> [f32; 2] {
    let w = screen.width().max(1.0);
    let h = screen.height().max(1.0);
    let aspect = w / h;
    [
        ((pos.x - screen.left()) / w - 0.5) * aspect,
        0.5 - (pos.y - screen.top()) / h,
    ]
}

fn is_valid_custom_wallpaper_file(path: &Path) -> bool {
    let ext = path
        .extension()
        .and_then(|s| s.to_str())
        .map(|s| s.to_ascii_lowercase())
        .unwrap_or_default();
    if !matches!(ext.as_str(), "png" | "jpg" | "jpeg" | "webp") {
        return false;
    }
    if !path.is_file() {
        return false;
    }
    std::fs::metadata(path)
        .map(|m| m.len() <= MAX_CUSTOM_WALLPAPER_BYTES)
        .unwrap_or(false)
}

fn layer_center(d: IonDepth) -> [f32; 2] {
    match d {
        IonDepth::Surface => [-0.31, -0.38],
        IonDepth::Dialogue => [-0.33, 0.0],
        IonDepth::MemoryAbyss => [-0.04, 0.0],
        IonDepth::Workshop => [0.0, 0.02],
        IonDepth::OpticsCore => [0.0, 0.0],
    }
}

fn layer_anchors(d: IonDepth) -> [[f32; 2]; soul_gfx::ION_MAX_MORPH_ORBS] {
    let [cx, cy] = layer_center(d);
    let (rx, ry) = match d {
        IonDepth::Surface => (0.28, 0.048),
        IonDepth::Dialogue => (0.27, 0.34),
        IonDepth::MemoryAbyss => (0.44, 0.30),
        IonDepth::Workshop => (0.46, 0.31),
        IonDepth::OpticsCore => (0.46, 0.32),
    };
    let mut pts = [[0.0_f32; 2]; soul_gfx::ION_MAX_MORPH_ORBS];
    for (i, slot) in pts.iter_mut().enumerate() {
        let a = (i as f32 / soul_gfx::ION_MAX_MORPH_ORBS as f32) * TAU;
        *slot = [cx + a.cos() * rx, cy + a.sin() * ry];
    }
    pts
}

impl IonOneShotState {
    pub(crate) fn visible_tab(&self) -> WorkspaceTab {
        match self.depth {
            IonDepth::Surface => WorkspaceTab::Stage,
            IonDepth::Dialogue => WorkspaceTab::Chat,
            IonDepth::MemoryAbyss => WorkspaceTab::Echo,
            IonDepth::OpticsCore => WorkspaceTab::Settings,
            IonDepth::Workshop => match self.workshop_sec {
                ToolsSubSection::Automation => WorkspaceTab::Events,
                ToolsSubSection::Collaboration => WorkspaceTab::Team,
                ToolsSubSection::Extensions | ToolsSubSection::Governance => WorkspaceTab::PluginsHub,
            },
        }
    }

    pub fn ensure_custom_loaded(&mut self, prefs_dir: &Path) {
        if self.custom_loaded {
            return;
        }
        self.custom_loaded = true;
        let path = prefs_dir.join(CUSTOM_WALLPAPERS_FILE);
        if let Ok(raw) = std::fs::read_to_string(path) {
            if let Ok(items) = serde_json::from_str::<Vec<IonCustomWallpaper>>(&raw) {
                self.custom_wallpapers = items
                    .into_iter()
                    .filter(|w| is_valid_custom_wallpaper_file(Path::new(&w.path)))
                    .collect();
            }
        }
    }

    pub fn save_custom(&self, prefs_dir: &Path) {
        let _ = std::fs::create_dir_all(prefs_dir);
        let path = prefs_dir.join(CUSTOM_WALLPAPERS_FILE);
        if let Ok(json) = serde_json::to_string_pretty(&self.custom_wallpapers) {
            if let Err(err) = std::fs::write(path, json) {
                eprintln!("[ion-oneshot] failed to save custom wallpapers: {err}");
            }
        }
    }

    pub fn register_custom_paths(&mut self, prefs_dir: &Path, paths: Vec<PathBuf>) -> Option<usize> {
        let palette_cols: [[u8; 3]; 6] = [
            [0xFF, 0xE1, 0x00],
            [0x55, 0xF4, 0xF1],
            [0x9D, 0xBE, 0xFF],
            [0xFF, 0x9E, 0xC4],
            [0x79, 0xE6, 0xBE],
            [0xC4, 0xA6, 0xFF],
        ];
        let mut first_added = None;
        for p in paths {
            if !is_valid_custom_wallpaper_file(&p) {
                continue;
            }
            let pstr = p.to_string_lossy().to_string();
            if let Some(pos) = self.custom_wallpapers.iter().position(|w| w.path == pstr) {
                if first_added.is_none() {
                    first_added = Some(pos);
                }
                continue;
            }
            let idx = self.custom_wallpapers.len();
            let title = p
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("自定义壁纸")
                .to_string();
            self.custom_wallpapers.push(IonCustomWallpaper {
                code: format!("{:02}", idx + 1),
                title,
                path: pstr,
                accent_rgb: palette_cols[idx % palette_cols.len()],
            });
            if first_added.is_none() {
                first_added = Some(idx);
            }
        }
        if first_added.is_some() {
            self.save_custom(prefs_dir);
        }
        first_added
    }

    /// Launch native OS image picker asynchronously. Returns `false` on unsupported platforms.
    pub fn open_file_picker(&mut self) -> bool {
        if self.file_picker_rx.is_some() {
            let timed_out = self
                .file_picker_started
                .map(|t| t.elapsed().as_secs() >= FILE_PICKER_TIMEOUT_SECS)
                .unwrap_or(true);
            if !timed_out {
                return true;
            }
            self.file_picker_rx = None;
            self.file_picker_started = None;
        }
        #[cfg(windows)]
        {
            let (tx, rx) = mpsc::channel();
            self.file_picker_rx = Some(rx);
            self.file_picker_started = Some(Instant::now());
            std::thread::spawn(move || {
                let ps_exe = std::env::var_os("SystemRoot")
                    .map(PathBuf::from)
                    .map(|r| r.join("System32").join("WindowsPowerShell").join("v1.0").join("powershell.exe"))
                    .filter(|p| p.is_file())
                    .unwrap_or_else(|| PathBuf::from("powershell.exe"));
                let ps = r#"Add-Type -AssemblyName System.Windows.Forms; $d = New-Object System.Windows.Forms.OpenFileDialog; $d.Title = '导入 P3R / 自定义星潮壁纸'; $d.Multiselect = $true; $d.Filter = '图片文件 (*.png;*.jpg;*.jpeg;*.webp)|*.png;*.jpg;*.jpeg;*.webp'; if ($d.ShowDialog() -eq [System.Windows.Forms.DialogResult]::OK) { [Console]::OutputEncoding = [System.Text.Encoding]::UTF8; foreach ($f in $d.FileNames) { Write-Output $f } }"#;
                let out = std::process::Command::new(ps_exe)
                    .args(["-NoProfile", "-STA", "-Command", ps])
                    .output();
                if let Ok(o) = out {
                    let paths = String::from_utf8_lossy(&o.stdout)
                        .lines()
                        .map(|s| s.trim())
                        .filter(|s| !s.is_empty())
                        .map(PathBuf::from)
                        .collect::<Vec<_>>();
                    let _ = tx.send(paths);
                } else {
                    let _ = tx.send(Vec::new());
                }
            });
            true
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    pub fn set_depth(&mut self, next: IonDepth, snap: bool) {
        let old = self.depth;
        if next == old && !snap {
            return;
        }
        self.depth = next;
        if snap {
            let ni = next.index() as f32;
            self.depth_z = ni;
            self.dim_now = next.dim_bg();
            self.drop_now = next.drop_gain();
            for (i, slot) in self.layer_springs.iter_mut().enumerate() {
                *slot = ((i as f32 - ni).clamp(-1.2, 1.2), 0.0);
            }
            self.morph_alpha = 0.0;
            self.morph_timer = 0.0;
            for r in &mut self.dive_rings {
                r.active = false;
                r.str_val = 0.0;
            }
        } else {
            self.trigger_dive_physics(old, next);
        }
    }

    fn spawn_dive_ring(&mut self, dir: f32, anchor: [f32; 2]) {
        let mut slot_idx = self.dive_rings.iter().position(|r| !r.active);
        if slot_idx.is_none() {
            slot_idx = self
                .dive_rings
                .iter()
                .enumerate()
                .max_by(|a, b| a.1.age.total_cmp(&b.1.age))
                .map(|(i, _)| i);
        }
        if let Some(idx) = slot_idx {
            self.dive_rings[idx] = IonDiveRing {
                x: anchor[0],
                y: anchor[1],
                rad: if dir > 0.0 { 0.08 } else { 1.05 },
                vel: if dir > 0.0 { 1.65 } else { -1.55 },
                str_val: 1.0,
                dir,
                active: true,
                age: 0.0,
            };
        }
    }

    fn trigger_dive_physics(&mut self, old_d: IonDepth, new_d: IonDepth) {
        let dir = if new_d.index() > old_d.index() { 1.0 } else { -1.0 };
        let anchor = if dir > 0.0 {
            layer_center(old_d)
        } else {
            layer_center(new_d)
        };
        self.spawn_dive_ring(dir, anchor);
        let old_pts = layer_anchors(old_d);
        let fresh = self.morph_alpha < 0.08;
        for i in 0..soul_gfx::ION_MAX_MORPH_ORBS {
            let ang = (i as f32 / soul_gfx::ION_MAX_MORPH_ORBS as f32) * TAU;
            let o = &mut self.morph_orbs[i];
            if fresh {
                o.x = old_pts[i][0];
                o.y = old_pts[i][1];
                let spd = if dir > 0.0 { 0.85 } else { -0.42 };
                o.vx = ang.cos() * spd;
                o.vy = ang.sin() * spd;
                o.r = 0.036 + (i % 3) as f32 * 0.011;
            } else {
                // Mid-flight interruption: KEEP live velocity and whip in a curved liquid arc!
                let sw = if i % 2 == 0 { 0.65 } else { -0.65 };
                o.vx += -ang.sin() * sw;
                o.vy += ang.cos() * sw;
            }
        }
        self.morph_alpha = self.morph_alpha.max(0.92);
        self.morph_timer = 0.58;
        ion::emit_ion_ui_fission_burst([0.34, 0.50], if dir > 0.0 { 0.95 } else { 0.70 });
    }

    pub fn trigger_wp_wave(&mut self, origin_aspect: [f32; 2]) {
        self.prev_wp_tex = self.cur_wp_tex;
        self.prev_wp_cover_uv = self.cur_wp_cover_uv;
        self.wp_wave = IonWpWave {
            x: origin_aspect[0],
            y: origin_aspect[1],
            rad: 0.02,
            str_val: 1.0,
            active: true,
        };
    }

    pub fn launch_flight_droplet(&mut self, from: Pos2, to: Pos2) {
        self.flight_from = from;
        self.flight_to = to;
        self.flight_t = 0.005;
        self.flight_active = true;
    }

    pub fn step_physics(&mut self, raw_dt: f32, slow_mo: bool) {
        let step_raw = raw_dt.clamp(0.004, 0.045);
        let dt = if slow_mo { step_raw * 0.35 } else { step_raw };
        self.shader_time = (self.shader_time + dt) % 6283.1853;
        let di = self.depth.index() as f32;
        self.depth_z += (di - self.depth_z) * (dt * 6.5).min(1.0);
        self.dim_now += (self.depth.dim_bg() - self.dim_now) * (dt * 6.5).min(1.0);
        self.drop_now += (self.depth.drop_gain() - self.drop_now) * (dt * 6.5).min(1.0);

        // 2-substep semi-implicit Euler second-order springs (k=210, c=21 -> ~3.7% overshoot)
        let h = dt * 0.5;
        let k = 210.0_f32;
        let c = 21.0_f32;
        for _ in 0..2 {
            for (i, slot) in self.layer_springs.iter_mut().enumerate() {
                let target = (i as f32 - di).clamp(-1.2, 1.2);
                let (mut z, mut v) = *slot;
                let acc = k * (target - z) - c * v;
                v += acc * h;
                z += v * h;
                *slot = (z, v);
            }
        }

        // 3 concurrent dive/surface rings
        let vel_damp = 0.58_f32.powf(dt);
        for r in &mut self.dive_rings {
            if !r.active {
                continue;
            }
            r.age += dt;
            r.rad += r.vel * dt;
            r.vel *= vel_damp;
            r.str_val -= dt / 0.70;
            if r.str_val <= 0.0 || r.rad > 1.65 || r.rad < 0.02 {
                r.active = false;
                r.str_val = 0.0;
            }
        }

        // 12 retargetable morph droplets
        let tgt = layer_anchors(self.depth);
        if self.morph_alpha > 0.002 || self.morph_timer > 0.0 {
            self.morph_timer = (self.morph_timer - dt).max(0.0);
            let damp = 0.05_f32.powf(dt);
            let mut sum_dist = 0.0_f32;
            for i in 0..soul_gfx::ION_MAX_MORPH_ORBS {
                let o = &mut self.morph_orbs[i];
                let dx = tgt[i][0] - o.x;
                let dy = tgt[i][1] - o.y;
                sum_dist += dx.hypot(dy);
                o.vx = (o.vx + dx * 56.0 * dt) * damp;
                o.vy = (o.vy + dy * 56.0 * dt) * damp;
                o.x += o.vx * dt;
                o.y += o.vy * dt;
            }
            let avg = sum_dist / soul_gfx::ION_MAX_MORPH_ORBS as f32;
            if self.morph_timer <= 0.0 && avg < 0.08 {
                self.morph_alpha = (self.morph_alpha - dt * 3.2).max(0.0);
            } else if self.morph_timer > 0.0 {
                self.morph_alpha = (self.morph_alpha + dt * 6.0).min(1.0);
            } else {
                self.morph_alpha = (self.morph_alpha - dt * 1.9).max(0.0);
            }
        }

        // Dual-texture wallpaper wave
        if self.wp_wave.active {
            self.wp_wave.rad += dt * 2.05;
            if self.wp_wave.rad > 2.4 {
                self.wp_wave.str_val = (self.wp_wave.str_val - dt * 3.0).max(0.0);
                if self.wp_wave.str_val <= 0.0 {
                    self.wp_wave.active = false;
                }
            }
        }

        // Parabolic send droplet
        if self.flight_active {
            self.flight_t += dt / 0.52;
            if self.flight_t >= 1.0 {
                self.flight_t = 0.0;
                self.flight_active = false;
            }
        }
    }

    pub fn is_animating(&self) -> bool {
        if self.flight_active || self.wp_wave.active || self.morph_alpha > 0.005 {
            return true;
        }
        if self.dive_rings.iter().any(|r| r.active) {
            return true;
        }
        let di = self.depth.index() as f32;
        for (i, &(z, v)) in self.layer_springs.iter().enumerate() {
            let target = (i as f32 - di).clamp(-1.2, 1.2);
            if (z - target).abs() > 0.003 || v.abs() > 0.004 {
                return true;
            }
        }
        false
    }

    pub fn dive_ring_uniforms(&self) -> [[f32; 4]; soul_gfx::ION_MAX_DIVE_RINGS] {
        let mut out = [[0.0_f32; 4]; soul_gfx::ION_MAX_DIVE_RINGS];
        for (i, r) in self.dive_rings.iter().enumerate() {
            out[i] = [
                r.x,
                r.y,
                r.rad.max(0.02),
                if r.active { r.str_val.max(0.0) * r.dir } else { 0.0 },
            ];
        }
        out
    }

    pub fn morph_orb_uniforms(&self) -> [[f32; 4]; soul_gfx::ION_MAX_MORPH_ORBS] {
        let mut out = [[0.0_f32; 4]; soul_gfx::ION_MAX_MORPH_ORBS];
        if self.morph_alpha <= 0.002 {
            return out;
        }
        for (i, o) in self.morph_orbs.iter().enumerate() {
            out[i] = [o.x, o.y, o.r * (0.78 + 0.42 * self.morph_alpha), o.tint];
        }
        out
    }

    pub fn flight_orb_uniform(&self, screen: Rect) -> [f32; 4] {
        if !self.flight_active || self.flight_t <= 0.01 || self.flight_t >= 0.99 {
            return [0.0; 4];
        }
        let u = self.flight_t.clamp(0.0, 1.0);
        let p0 = self.flight_from;
        let p2 = self.flight_to;
        let cx = p0.x + 95.0;
        let cy = p0.y.min(p2.y) - 130.0;
        let bx = (1.0 - u) * (1.0 - u) * p0.x + 2.0 * (1.0 - u) * u * cx + u * u * p2.x;
        let by = (1.0 - u) * (1.0 - u) * p0.y + 2.0 * (1.0 - u) * u * cy + u * u * p2.y;
        let ap = to_aspect(pos2(bx, by), screen);
        [ap[0], ap[1], 0.044 + 0.020 * (u * std::f32::consts::PI).sin(), 1.0]
    }
}

fn build_tactical_glass_card_shapes(
    rect: Rect,
    tp: &ThemePalette,
    chamfer: [f32; 4],
    border_alpha: u8,
    fill_alpha_override: Option<u8>,
) -> Vec<Shape> {
    let dark_a = fill_alpha_override.unwrap_or(168);
    let light_a = fill_alpha_override.map(|a| a.max(206)).unwrap_or(212);
    let mut st = SdfSurfaceStyle::from_theme(
        tp,
        None,
        Some(if tp.is_light {
            Color32::from_rgba_unmultiplied(0xF6, 0xFA, 0xFE, light_a)
        } else {
            Color32::from_rgba_unmultiplied(0x07, 0x16, 0x2B, dark_a)
        }),
        Some(tp.accent_primary),
        None,
        true,
        None,
    );
    st.shape = ClipShape::Chamfer45 { corners: chamfer };
    st.border_width = 1.05;
    st.border_color = if tp.is_light {
        Color32::from_rgba_unmultiplied(0x0A, 0x36, 0x62, border_alpha.min(180))
    } else {
        palette::with_alpha(tp.accent_primary, border_alpha)
    };
    st.border_color_alt = palette::with_alpha(tp.accent_secondary, border_alpha.saturating_sub(20));
    st.dual_rail_glow = if tp.is_light { 0.06 } else { 0.26 };
    st.caustic_gain = if tp.is_light { 0.22 } else { 0.65 };
    st.ion_tactical_ticks = 0.90;
    st.shadow_blur = if tp.is_light { 10.0 } else { 14.0 };
    let mut shapes = soul_gfx::build_sdf_surface_shapes(rect, &st);
    let tick_col = if tp.is_light {
        Color32::from_rgb(0x9C, 0x7A, 0x00)
    } else {
        ION_TACTICAL_YELLOW
    };
    shapes.push(Shape::line_segment(
        [rect.left_top() + vec2(0.0, 9.0), rect.left_top() + vec2(9.0, 0.0)],
        Stroke::new(2.0_f32, tick_col),
    ));
    let br_col = if tp.is_light {
        Color32::from_rgb(0x0A, 0x4E, 0x86)
    } else {
        tp.accent_primary
    };
    shapes.push(Shape::line_segment(
        [rect.right_bottom() - vec2(9.0, 0.0), rect.right_bottom() - vec2(0.0, 9.0)],
        Stroke::new(2.0_f32, br_col),
    ));
    shapes
}

fn draw_tactical_glass_card(
    painter: &Painter,
    rect: Rect,
    tp: &ThemePalette,
    chamfer: [f32; 4],
    border_alpha: u8,
) {
    painter.add(Shape::Vec(build_tactical_glass_card_shapes(
        rect,
        tp,
        chamfer,
        border_alpha,
        None,
    )));
}

fn draw_dense_glass_shell(painter: &Painter, rect: Rect, tp: &ThemePalette) {
    painter.add(Shape::Vec(build_tactical_glass_card_shapes(
        rect,
        tp,
        [14.0, 3.0, 14.0, 3.0],
        180,
        Some(194),
    )));
}

/// Endfield-style 45° diagonal hazard stripe header strip with tactical yellow tag & monospace badge.
fn draw_hazard_header_strip(
    painter: &Painter,
    card_rect: Rect,
    tag: &str,
    title: &str,
    right_badge: &str,
    tp: &ThemePalette,
) {
    let hdr_h = 28.0_f32;
    let hr = Rect::from_min_max(
        pos2(card_rect.left() + 1.0, card_rect.top() + 1.0),
        pos2(card_rect.right() - 1.0, (card_rect.top() + hdr_h).min(card_rect.bottom())),
    );
    let hp = painter.with_clip_rect(hr);
    hp.rect_filled(
        hr,
        CornerRadius::ZERO,
        if tp.is_light {
            Color32::from_rgba_unmultiplied(0xE8, 0xF1, 0xFA, 175)
        } else {
            Color32::from_rgba_unmultiplied(0x0A, 0x1E, 0x38, 175)
        },
    );
    let stripe_col = if tp.is_light {
        Color32::from_rgba_unmultiplied(0x9C, 0x7A, 0x00, 22)
    } else {
        Color32::from_rgba_unmultiplied(0xFF, 0xE1, 0x00, 24)
    };
    let mut sx = hr.left() - hdr_h;
    while sx < hr.right() + hdr_h {
        hp.line_segment(
            [pos2(sx, hr.bottom()), pos2(sx + hdr_h, hr.top())],
            Stroke::new(4.2_f32, stripe_col),
        );
        sx += 13.0;
    }
    hp.line_segment(
        [pos2(hr.left(), hr.bottom() - 0.5), pos2(hr.right(), hr.bottom() - 0.5)],
        Stroke::new(1.0_f32, palette::with_alpha(tp.accent_primary, 130)),
    );
    let mut tx = hr.left() + 12.0;
    if !tag.is_empty() {
        let tg = hp.layout_no_wrap(tag.to_string(), FontId::monospace(11.0), ION_TACTICAL_INK);
        let tr = Rect::from_min_size(pos2(tx, hr.center().y - 9.0), vec2(tg.size().x + 12.0, 18.0));
        hp.rect_filled(tr, CornerRadius::same(2), ION_TACTICAL_YELLOW);
        hp.galley(pos2(tr.left() + 6.0, tr.center().y - tg.size().y * 0.5), tg, ION_TACTICAL_INK);
        tx = tr.right() + 9.0;
    }
    hp.text(
        pos2(tx, hr.center().y),
        Align2::LEFT_CENTER,
        title,
        FontId::proportional(12.2),
        tp.text_primary,
    );
    if !right_badge.is_empty() {
        hp.text(
            pos2(hr.right() - 12.0, hr.center().y),
            Align2::RIGHT_CENTER,
            right_badge,
            FontId::monospace(11.0),
            tp.accent_primary,
        );
    }
}

/// Hard-clipped glass shell with Endfield hazard header guaranteeing zero child overflow past border.
fn render_clamped_panel_shell(
    ctx: &egui::Context,
    id: &str,
    rect: Rect,
    tag: &str,
    title: &str,
    right_badge: &str,
    tp: &ThemePalette,
    add_contents: impl FnOnce(&mut Ui),
) {
    let inner = Rect::from_min_max(
        pos2(rect.left() + 12.0, rect.top() + 36.0),
        pos2((rect.right() - 12.0).max(rect.left() + 40.0), (rect.bottom() - 12.0).max(rect.top() + 48.0)),
    );
    egui::Area::new(Id::new(id))
        .order(Order::Middle)
        .fixed_pos(rect.min)
        .show(ctx, |ui| {
            let _ = ui.allocate_exact_size(rect.size(), Sense::hover());
            draw_dense_glass_shell(ui.painter(), rect, tp);
            draw_hazard_header_strip(ui.painter(), rect, tag, title, right_badge, tp);
            ui.allocate_new_ui(
                egui::UiBuilder::new()
                    .max_rect(inner)
                    .layout(egui::Layout::top_down(Align::Min)),
                |inner_ui| {
                    inner_ui.set_clip_rect(inner);
                    inner_ui.set_max_size(inner.size());
                    add_contents(inner_ui);
                },
            );
        });
}

/// Custom ION tactical slider: ultra-thin rail, glowing cyan fill, sharp `#FFE100` vertical thumb.
fn draw_ion_tactical_slider(
    ui: &mut Ui,
    id_salt: &str,
    width: f32,
    label: &str,
    vtxt: String,
    val: &mut f32,
    range: std::ops::RangeInclusive<f32>,
    tp: &ThemePalette,
) -> bool {
    let mut changed = false;
    let lo = *range.start();
    let hi = *range.end();
    let span = (hi - lo).max(1e-5);
    ui.vertical(|ui| {
        ui.set_width(width);
        ui.spacing_mut().item_spacing.y = 3.0;
        ui.horizontal(|ui| {
            ui.set_width(width);
            ui.label(egui::RichText::new(label).size(11.0).color(tp.text_secondary));
            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                ui.label(crate::ui_kit::mono_meta(vtxt, 11.0, tp.accent_primary));
            });
        });
        let (tr, resp) = ui.allocate_exact_size(vec2(width, 20.0), Sense::click_and_drag());
        let id = ui.make_persistent_id(id_salt);
        let _ = id;
        if resp.hovered() || resp.dragged() {
            ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
        }
        if (resp.clicked() || resp.dragged()) && tr.width() > 8.0 {
            if let Some(pos) = resp.interact_pointer_pos() {
                let t = ((pos.x - (tr.left() + 4.0)) / (tr.width() - 8.0)).clamp(0.0, 1.0);
                let next = lo + t * span;
                if (next - *val).abs() > 1e-5 {
                    *val = next;
                    changed = true;
                }
            }
        }
        let norm = ((*val - lo) / span).clamp(0.0, 1.0);
        let rail_y = tr.center().y;
        let x0 = tr.left() + 4.0;
        let x1 = tr.right() - 4.0;
        let tx = x0 + (x1 - x0) * norm;
        let rail_bg = if tp.is_light {
            Color32::from_rgba_unmultiplied(0x0A, 0x36, 0x62, 52)
        } else {
            Color32::from_rgba_unmultiplied(0x90, 0xC8, 0xF0, 56)
        };
        ui.painter().line_segment([pos2(x0, rail_y), pos2(x1, rail_y)], Stroke::new(2.0_f32, rail_bg));
        ui.painter().line_segment([pos2(x0, rail_y), pos2(tx, rail_y)], Stroke::new(2.2_f32, tp.accent_primary));
        let thumb_col = if tp.is_light { Color32::from_rgb(0xC2, 0x98, 0x00) } else { ION_TACTICAL_YELLOW };
        let thumb = Rect::from_center_size(pos2(tx, rail_y), vec2(7.0, 15.0));
        ui.painter().rect_filled(thumb, CornerRadius::same(1), thumb_col);
        ui.painter().rect_stroke(thumb, CornerRadius::same(1), Stroke::new(0.8_f32, ION_TACTICAL_INK), StrokeKind::Inside);
    });
    changed
}

fn draw_chamfer_gradient_btn(
    ui: &mut Ui,
    size: egui::Vec2,
    label: &str,
    active: bool,
    tp: &ThemePalette,
) -> egui::Response {
    if !active {
        return draw_chamfer_btn(ui, size, label, false, false, tp);
    }
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
        r,
        ClipShape::Chamfer45 {
            corners: [6.0, 1.5, 6.0, 1.5],
        },
    );
    let left_col = Color32::from_rgb(0xFF, 0xE1, 0x00);
    let right_col = Color32::from_rgb(0x55, 0xF4, 0xF1);
    let mut mesh = egui::epaint::Mesh::default();
    let n = pts.len() as u32;
    for pt in &pts {
        let t = ((pt.x - r.left()) / r.width().max(1.0)).clamp(0.0, 1.0);
        let c = palette::mix_color(left_col, right_col, t, 255);
        mesh.colored_vertex(*pt, c);
    }
    for i in 1..(n - 1) {
        mesh.add_triangle(0, i, i + 1);
    }
    ui.painter().add(Shape::mesh(mesh));
    ui.painter().add(Shape::closed_line(pts, Stroke::new(1.1_f32, left_col)));
    let galley = ui.painter().layout_no_wrap(label.to_string(), FontId::proportional(11.8), ION_TACTICAL_INK);
    let total_w = galley.size().x + 16.0;
    let sx = r.center().x - total_w * 0.5 + 5.0;
    paint_four_star_vec(ui.painter(), pos2(sx, r.center().y), 4.6, ION_TACTICAL_INK);
    ui.painter().galley(pos2(sx + 10.0, r.center().y - galley.size().y * 0.5), galley, ION_TACTICAL_INK);
    resp
}

fn draw_chamfer_btn(
    ui: &mut Ui,
    size: egui::Vec2,
    label: &str,
    filled_yellow: bool,
    gradient_bfly: bool,
    tp: &ThemePalette,
) -> egui::Response {
    let (r, resp) = ui.allocate_exact_size(size, Sense::click());
    if resp.hovered() {
        ui.ctx().set_cursor_icon(CursorIcon::PointingHand);
    }
    let pts = soul_gfx::fallback_cpu::build_shape_perimeter_points(
        r,
        ClipShape::Chamfer45 {
            corners: [6.0, 1.5, 6.0, 1.5],
        },
    );
    let fill = if gradient_bfly {
        Color32::from_rgb(0x55, 0xF4, 0xF1)
    } else if filled_yellow {
        if resp.hovered() {
            Color32::from_rgb(0xFF, 0xEC, 0x48)
        } else {
            ION_TACTICAL_YELLOW
        }
    } else if resp.hovered() {
        palette::with_alpha(tp.accent_primary, 52)
    } else if tp.is_light {
        Color32::from_rgba_unmultiplied(0xE8, 0xF1, 0xFA, 232)
    } else {
        Color32::from_rgba_unmultiplied(0x0B, 0x1E, 0x38, 196)
    };
    let stroke = if filled_yellow || gradient_bfly {
        Stroke::new(1.0_f32, ION_TACTICAL_YELLOW)
    } else {
        Stroke::new(
            0.9_f32,
            if resp.hovered() {
                tp.accent_primary
            } else {
                palette::with_alpha(tp.hairline, 180)
            },
        )
    };
    ui.painter().add(Shape::convex_polygon(pts, fill, stroke));
    let txt_col = if filled_yellow || gradient_bfly {
        ION_TACTICAL_INK
    } else {
        tp.text_primary
    };
    ui.painter().text(
        r.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(11.6),
        txt_col,
    );
    resp
}

fn effective_ion_oneshot_palette(base: &ThemePalette, light_mode: bool) -> ThemePalette {
    if !light_mode || base.is_light {
        return *base;
    }
    let mut tp = *base;
    tp.is_light = true;
    tp.bg_void = Color32::from_rgb(0xEE, 0xF4, 0xFB);
    tp.bg_deep = Color32::from_rgb(0xDC, 0xE7, 0xF3);
    tp.bg_chrome = Color32::from_rgba_unmultiplied(0xF6, 0xFA, 0xFE, 224);
    tp.bg_input = Color32::from_rgba_unmultiplied(0xE8, 0xF1, 0xFA, 232);
    tp.surface_0 = Color32::from_rgb(0xF4, 0xF8, 0xFD);
    tp.surface_1 = Color32::from_rgb(0xEA, 0xF2, 0xFB);
    tp.surface_2 = Color32::from_rgb(0xDD, 0xE8, 0xF4);
    tp.text_primary = Color32::from_rgb(0x0B, 0x19, 0x2E);
    tp.text_secondary = Color32::from_rgb(0x3B, 0x55, 0x73);
    tp.hairline = Color32::from_rgba_unmultiplied(0x0B, 0x2A, 0x4E, 72);
    tp.accent_primary = Color32::from_rgb(0x02, 0x73, 0xB8);
    tp.accent_secondary = Color32::from_rgb(0x00, 0x8F, 0xA8);
    tp.semantic_ok = Color32::from_rgb(0x0A, 0x7A, 0x48);
    tp.semantic_warn = Color32::from_rgb(0xA6, 0x5E, 0x00);
    tp.semantic_err = Color32::from_rgb(0xC0, 0x22, 0x2E);
    tp
}

fn sync_egui_visuals_for_oneshot(ctx: &egui::Context, tp: &ThemePalette, last: &mut Option<(u64, bool)>) {
    // Two different dark palettes are not interchangeable.
    let key = (theme::palette_epoch(), tp.is_light);
    if *last == Some(key) { return; }
    *last = Some(key);
    let mut visuals = theme::build_visuals_for_palette(*tp);
    visuals.override_text_color = Some(tp.text_primary);
    visuals.extreme_bg_color = tp.bg_input;
    visuals.widgets.noninteractive.bg_fill = Color32::TRANSPARENT;
    visuals.widgets.inactive.bg_fill = tp.bg_input;
    visuals.widgets.hovered.bg_fill = palette::with_alpha(tp.accent_primary, 40);
    visuals.widgets.active.bg_fill = palette::with_alpha(tp.accent_primary, 70);
    visuals.selection.bg_fill = palette::with_alpha(tp.accent_primary, 96);
    visuals.selection.stroke = Stroke::new(1.0_f32, tp.accent_primary);
    ctx.set_visuals(visuals);
}

fn short_settings_label(sub: SettingsSubTab) -> &'static str {
    match sub {
        SettingsSubTab::ModelAndCore => "模型核心",
        SettingsSubTab::ThemeCenter => "主题中心",
        SettingsSubTab::HostsAndWorkspaces => "宿主空间",
        SettingsSubTab::MobilePairing => "手机配对",
        SettingsSubTab::SoulArk => "灵魂方舟",
        SettingsSubTab::Notify => "声音播报",
        SettingsSubTab::DeveloperEcosystem => "开发生态",
    }
}

fn short_workshop_label(sec: ToolsSubSection) -> &'static str {
    match sec {
        ToolsSubSection::Automation => "自动化 · AuraBot",
        ToolsSubSection::Collaboration => "协作 · Swarm",
        ToolsSubSection::Extensions => "扩展 · 插件MCP",
        ToolsSubSection::Governance => "治理 · 四台账",
    }
}

fn shell_bounds(screen: Rect) -> Rect {
    let left = screen.left() + 104.0;
    let right = screen.right() - 62.0;
    let top = screen.top() + 54.0;
    let bottom = screen.bottom() - 28.0;
    Rect::from_min_max(
        pos2(left, top),
        pos2(right.max(left + 320.0), bottom.max(top + 280.0)),
    )
}

impl AgentSoulApp {
    /// Returns `true` when ION One-Shot v6.3 OS owns the entire desktop window.
    pub(crate) fn is_ion_oneshot_active(&self) -> bool {
        ion::is_ion_preset_active()
            && !self.low_power_lite_mode
            && self.wallpaper_mount.is_none()
            && !self.settings.wizard_open
            && !self.setup_wizard.open
    }

    /// Map any `WorkspaceTab` jump (from Command Palette, slash commands, or plugins) cleanly
    /// into the matching ION One-Shot depth & sub-view without dropping the user out of ION.
    pub(crate) fn sync_ion_oneshot_from_tab(&mut self, tab: WorkspaceTab) {
        match tab {
            WorkspaceTab::Chat => {
                self.ion_oneshot.set_depth(IonDepth::Dialogue, false);
            }
            WorkspaceTab::Stage => {
                self.ion_oneshot.surface_view = match self.stage_sub_tab {
                    StageSubTab::Vital => IonSurfaceView::Vital,
                    StageSubTab::Live2D => IonSurfaceView::Live2D,
                };
                self.ion_oneshot.set_depth(IonDepth::Surface, false);
            }
            WorkspaceTab::Vital => {
                self.stage_sub_tab = StageSubTab::Vital;
                self.ion_oneshot.surface_view = IonSurfaceView::Vital;
                self.ion_oneshot.set_depth(IonDepth::Surface, false);
            }
            WorkspaceTab::Echo => {
                self.ion_oneshot.memory_view = match self.memory_view_tab {
                    MemoryViewTab::Echo => IonMemoryView::EchoHub,
                    MemoryViewTab::Cognitive => IonMemoryView::Cognitive,
                    MemoryViewTab::DejaVu => IonMemoryView::DejaVu,
                };
                self.ion_oneshot.set_depth(IonDepth::MemoryAbyss, false);
            }
            WorkspaceTab::Cognitive => {
                self.memory_view_tab = MemoryViewTab::Cognitive;
                self.ion_oneshot.memory_view = IonMemoryView::Cognitive;
                self.ion_oneshot.set_depth(IonDepth::MemoryAbyss, false);
            }
            WorkspaceTab::DejaVu => {
                self.memory_view_tab = MemoryViewTab::DejaVu;
                self.ion_oneshot.memory_view = IonMemoryView::DejaVu;
                self.ion_oneshot.set_depth(IonDepth::MemoryAbyss, false);
            }
            WorkspaceTab::Events => {
                self.ion_oneshot.workshop_sec = ToolsSubSection::Automation;
                self.ion_oneshot.set_depth(IonDepth::Workshop, false);
            }
            WorkspaceTab::Team | WorkspaceTab::Committee => {
                self.ion_oneshot.workshop_sec = ToolsSubSection::Collaboration;
                self.ion_oneshot.set_depth(IonDepth::Workshop, false);
            }
            WorkspaceTab::PluginsHub => {
                self.ion_oneshot.workshop_sec = ToolsSubSection::Extensions;
                self.ion_oneshot.set_depth(IonDepth::Workshop, false);
            }
            WorkspaceTab::Settings => {
                self.ion_oneshot.core_view = IonCoreView::Settings(self.settings.sub_tab);
                self.ion_oneshot.set_depth(IonDepth::OpticsCore, false);
            }
        }
    }

    /// Resolve active wallpaper texture + cover UV for the current pack (ION8 / P3R / Custom).
    pub(crate) fn resolve_ion_oneshot_backdrop(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
    ) -> Option<(TextureId, [usize; 2], [f32; 4])> {
        let current = active_theme();
        let actor = self.ion_oneshot.depth == IonDepth::Surface
            && self.ion_oneshot.surface_view == IonSurfaceView::Live2D;
        if ion::is_focus_solid_canvas(self.effective_ion_window_mode()) {
            return None;
        }
        let cover = |(id, sz)| {
            let uv = compute_cover_uv(screen, sz, 0.72, 0.16);
            (id, sz, [uv.min.x, uv.min.y, uv.max.x, uv.max.y])
        };
        if actor && !self.pure_wallpaper_mode {
            return self.live2d_bank.ion_scenery(ctx, true)
                .map(|h| cover((h.id(), h.size())));
        }
        if let Some(choice)=self.pinned_background(ctx,actor) {return choice.map(cover);}
        if current != ThemeId::IonTide {
            if current == ThemeId::P3rReload {
                let unpack = &self.theme_center.draft_overrides;
                let cast = unpack.p3r_cast_id.as_deref();
                let entry = unpack.p3r_wallpaper_slug.as_deref()
                    .and_then(|slug| self.p3r_wallpapers.find_by_slug(slug))
                    .or_else(|| cast.and_then(|id| self.find_p3r_wallpaper_for_cast(id))).cloned();
                if let Some(entry) = entry {
                    if let Some(v) = self.v22_tex_cache.load_p3r_wallpaper_full_with_meta(ctx, &entry) {
                        return Some(cover((v.tex_id, v.size)));
                    }
                }
                return self.v22_tex_cache.load_theme_backdrop_for_cast(ctx, &self.v22_assets, current, cast).map(cover);
            }
            return self.v22_tex_cache.load_theme_backdrop(ctx, &self.v22_assets, current).map(cover);
        }
        if !self.theme_center.wallpapers.is_empty() {
            return self.v22_tex_cache.load_theme_backdrop(ctx,&self.v22_assets,current).map(cover);
        }
        self.ion_oneshot.ensure_custom_loaded(&self.prefs_dir);
        let cfg = active_ion_optics_config();
        let pair = match cfg.active_pack {
            IonWallpaperPack::Ion8 => self.v22_tex_cache.load_ion_gallery_backdrop(
                ctx,
                &self.v22_assets,
                cfg.wallpaper_index,
            ),
            IonWallpaperPack::P3r => {
                let entries = self.p3r_wallpapers.entries();
                if entries.is_empty() {
                    self.v22_tex_cache.load_ion_gallery_backdrop(
                        ctx,
                        &self.v22_assets,
                        cfg.wallpaper_index,
                    )
                } else {
                    let idx = self.ion_oneshot.active_p3r_idx % entries.len();
                    let entry = entries[idx].clone();
                    self.v22_tex_cache
                        .load_p3r_wallpaper_full_with_meta(ctx, &entry)
                        .map(|v| (v.tex_id, v.size))
                }
            }
            IonWallpaperPack::Custom => {
                if self.ion_oneshot.custom_wallpapers.is_empty() {
                    self.v22_tex_cache.load_ion_gallery_backdrop(
                        ctx,
                        &self.v22_assets,
                        cfg.wallpaper_index,
                    )
                } else {
                    let idx =
                        self.ion_oneshot.active_custom_idx % self.ion_oneshot.custom_wallpapers.len();
                    let path = PathBuf::from(&self.ion_oneshot.custom_wallpapers[idx].path);
                    self.v22_tex_cache.load_custom_wallpaper_file(ctx, &path)
                }
            }
        };
        pair.map(cover)
    }

    pub(crate) fn ion_oneshot_select_pack_item(
        &mut self,
        pack: IonWallpaperPack,
        idx: usize,
        origin_aspect: [f32; 2],
    ) {
        use crate::app_background::Wallpaper;
        let mut cfg = active_ion_optics_config();
        let (next,choice)=match pack {
            IonWallpaperPack::Ion8=>{
                let index=idx%ION_WALLPAPER_GALLERY.len();
                (index,Wallpaper::Ion(ION_WALLPAPER_GALLERY[index].slug.into()))
            }
            IonWallpaperPack::P3r=>{
                let list=self.p3r_wallpapers.entries();
                if list.is_empty(){self.show_toast("当前没有可用的 P3R 壁纸",false);return;}
                let index=idx%list.len();
                (index,Wallpaper::P3r(list[index].slug.clone()))
            }
            IonWallpaperPack::Custom=>{
                let list=&self.ion_oneshot.custom_wallpapers;
                if list.is_empty(){self.show_toast("请先导入本地壁纸",false);return;}
                let index=idx%list.len();
                (index,Wallpaper::Local(list[index].code.clone()))
            }
        };
        if !self.commit_wallpaper(choice){return;}
        cfg.active_pack=pack;
        match pack {
            IonWallpaperPack::Ion8 => cfg.wallpaper_index = next,
            IonWallpaperPack::P3r => self.ion_oneshot.active_p3r_idx = next,
            IonWallpaperPack::Custom => self.ion_oneshot.active_custom_idx = next,
        }
        set_active_ion_optics_config(cfg);
        self.ion_oneshot.trigger_wp_wave(origin_aspect);
    }

    /// Main entry point for the full-screen zero-topbar/zero-sidebar ION v6.3 One-Shot OS.
    pub(crate) fn render_ion_oneshot_shell(&mut self, ctx: &egui::Context, dt: f32) {
        ctx.data_mut(|d| d.insert_temp(Id::new("ion_oneshot_shell_active"), true));
        let screen = ctx.screen_rect();
        let motion_mode = theme::active_motion_mode();
        let mut cfg = active_ion_optics_config();
        let base_tp = active_palette();
        let tp = effective_ion_oneshot_palette(&base_tp, cfg.light_mode);
        sync_egui_visuals_for_oneshot(ctx, &tp, &mut self.ion_oneshot.last_visuals);

        // Poll non-blocking file picker & drag-and-drop imports
        let mut imported_paths = Vec::new();
        if let Some(rx) = &self.ion_oneshot.file_picker_rx {
            match rx.try_recv() {
                Ok(paths) => {
                    imported_paths.extend(paths);
                    self.ion_oneshot.file_picker_rx = None;
                    self.ion_oneshot.file_picker_started = None;
                }
                Err(mpsc::TryRecvError::Disconnected) => {
                    self.ion_oneshot.file_picker_rx = None;
                    self.ion_oneshot.file_picker_started = None;
                }
                Err(mpsc::TryRecvError::Empty) => {}
            }
        }
        let dropped = ctx.input(|i| {
            i.raw
                .dropped_files
                .iter()
                .filter_map(|f| f.path.clone())
                .collect::<Vec<_>>()
        });
        imported_paths.extend(dropped);
        if !imported_paths.is_empty() {
            if let Some(first_idx) = self
                .ion_oneshot
                .register_custom_paths(&self.prefs_dir, imported_paths)
            {
                self.ion_oneshot_select_pack_item(IonWallpaperPack::Custom, first_idx, [0.0, 0.0]);
                self.show_toast("已导入自定义壁纸并触发棱镜水波切入", true);
            }
        }

        // Keyboard navigation (ArrowUp/ArrowDown dive, S slow-mo, Esc exits pure wallpaper)
        let wants_kb = ctx.wants_keyboard_input();
        if !wants_kb && !self.palette_state.open && !ctx.input(|i| i.modifiers.any()) {
            let (up, dn, toggle_s, esc) = ctx.input(|i| {
                (
                    i.key_pressed(Key::ArrowUp),
                    i.key_pressed(Key::ArrowDown),
                    i.key_pressed(Key::S),
                    i.key_pressed(Key::Escape),
                )
            });
            if esc && self.pure_wallpaper_mode {
                self.pure_wallpaper_mode = false;
            } else {
                if up && self.ion_oneshot.depth.index() > 0 {
                    let prev = IonDepth::from_index(self.ion_oneshot.depth.index() - 1);
                    self.ion_oneshot.set_depth(prev, false);
                }
                if dn && self.ion_oneshot.depth.index() < DEPTH_COUNT - 1 {
                    let next = IonDepth::from_index(self.ion_oneshot.depth.index() + 1);
                    self.ion_oneshot.set_depth(next, false);
                }
                if toggle_s {
                    cfg.slow_mo = !cfg.slow_mo;
                    set_active_ion_optics_config(cfg);
                }
            }
        }

        // Mouse-wheel diving ONLY over the left depth ruler or on 0m PureSea (never hijacks inner scroll!)
        let hover_ptr = ctx.input(|i| i.pointer.hover_pos());
        let wheel_allowed = hover_ptr
            .map(|p| {
                p.x < screen.left() + 92.0
                    || (self.ion_oneshot.depth == IonDepth::Surface
                        && self.ion_oneshot.surface_view == IonSurfaceView::PureSea)
            })
            .unwrap_or(false);
        if !self.pure_wallpaper_mode && wheel_allowed {
            let scroll_y = ctx.input(|i| i.raw_scroll_delta.y);
            if scroll_y.abs() > 14.0 && (self.elapsed - self.ion_oneshot.last_wheel_t) > 0.085 {
                self.ion_oneshot.last_wheel_t = self.elapsed;
                let cur_i = self.ion_oneshot.depth.index() as i32;
                let next_i = (cur_i + if scroll_y < 0.0 { 1 } else { -1 })
                    .clamp(0, (DEPTH_COUNT - 1) as i32) as usize;
                let next = IonDepth::from_index(next_i);
                self.ion_oneshot.set_depth(next, false);
            }
        }

        // Advance interruptible physics & resolve backdrop texture
        let full_motion = motion_mode == theme::MotionMode::Full;
        if full_motion {
            self.ion_oneshot.step_physics(dt, cfg.slow_mo);
        } else {
            // Reduce effects, never the set of reachable pages.
            let depth = self.ion_oneshot.depth;
            if self.ion_oneshot.is_animating() { self.ion_oneshot.set_depth(depth, true); }
            self.ion_oneshot.flight_active = false;
            self.ion_oneshot.wp_wave.active = false;
            self.ion_oneshot.prev_wp_tex = None;
        }
        if let Some((tex_id, _sz, cov)) = self.resolve_ion_oneshot_backdrop(ctx, screen) {
            self.ion_oneshot.cur_wp_tex = Some(tex_id);
            self.ion_oneshot.cur_wp_cover_uv = cov;
        } else {
            self.ion_oneshot.cur_wp_tex = None;
            self.ion_oneshot.prev_wp_tex = None;
        }

        let bg_painter = ctx.layer_painter(egui::LayerId::background());
        if full_motion {
            // Upload fluid frame with 0-frame latency RIGHT before painting the GL backdrop
            let mut fluid_frame = soul_gfx::current_ion_fluid_frame();
            fluid_frame.oneshot_active = true;
            fluid_frame.depth_z = self.ion_oneshot.depth_z;
            fluid_frame.dim_bg = self.ion_oneshot.dim_now;
            fluid_frame.drop_gain = self.ion_oneshot.drop_now;
            fluid_frame.dive_rings = self.ion_oneshot.dive_ring_uniforms();
            fluid_frame.morph_orbs = self.ion_oneshot.morph_orb_uniforms();
            fluid_frame.morph_alpha = self.ion_oneshot.morph_alpha;
            fluid_frame.bridge_seg = self.ion_oneshot.bridge_seg;
            fluid_frame.bridge_meta = self.ion_oneshot.bridge_meta;
            fluid_frame.flight_orb = self.ion_oneshot.flight_orb_uniform(screen);
            fluid_frame.wp_wave = [
                self.ion_oneshot.wp_wave.x,
                self.ion_oneshot.wp_wave.y,
                self.ion_oneshot.wp_wave.rad,
                if self.ion_oneshot.wp_wave.active {
                    self.ion_oneshot.wp_wave.str_val
                } else {
                    0.0
                },
            ];
            fluid_frame.cur_wp_tex = self.ion_oneshot.cur_wp_tex;
            fluid_frame.cur_wp_cover_uv = self.ion_oneshot.cur_wp_cover_uv;
            fluid_frame.prev_wp_tex = self.ion_oneshot.prev_wp_tex;
            fluid_frame.prev_wp_cover_uv = self.ion_oneshot.prev_wp_cover_uv;
            soul_gfx::update_ion_fluid_frame(fluid_frame);

            // Full-screen OpenGL 3.3 One-Shot canvas (drawn behind all layers, zero dark scrim!)
            soul_gfx::paint_ion_star_tide_backdrop(
                &bg_painter,
                screen,
                &tp,
                self.ion_fluid
                    .to_input(self.ion_oneshot.shader_time, 1.0, 0.0, motion_mode),
            );
        } else {
            bg_painter.rect_filled(screen, 0.0, tp.bg_void);
            if let Some(tex) = self.ion_oneshot.cur_wp_tex {
                let [x, y, u, v] = self.ion_oneshot.cur_wp_cover_uv;
                bg_painter.image(tex, screen, Rect::from_min_max(pos2(x,y),pos2(u,v)), Color32::WHITE);
            }
        }

        // If pure wallpaper mode is active, keep only the tiny exit pill
        if self.pure_wallpaper_mode {
            self.render_pure_wallpaper_exit_pill(ctx);
            self.schedule_ion_frame(ctx, full_motion);
            return;
        }

        // Parabolic flight comet overlay (foreground)
        if self.ion_oneshot.flight_active
            && self.ion_oneshot.flight_t > 0.01
            && self.ion_oneshot.flight_t < 0.99
        {
            let fg = ctx.layer_painter(egui::LayerId::new(Order::Foreground, Id::new("ion_os_flight")));
            let u = self.ion_oneshot.flight_t.clamp(0.0, 1.0);
            let p0 = self.ion_oneshot.flight_from;
            let p2 = self.ion_oneshot.flight_to;
            let cx = p0.x + 95.0;
            let cy = p0.y.min(p2.y) - 130.0;
            let mut prev = p0;
            for k in 1..=16 {
                let t = k as f32 / 16.0;
                let pt = pos2(
                    (1.0 - t) * (1.0 - t) * p0.x + 2.0 * (1.0 - t) * t * cx + t * t * p2.x,
                    (1.0 - t) * (1.0 - t) * p0.y + 2.0 * (1.0 - t) * t * cy + t * t * p2.y,
                );
                if k % 2 == 1 {
                    fg.line_segment(
                        [prev, pt],
                        Stroke::new(2.2_f32, palette::with_alpha(ION_TACTICAL_YELLOW, 220)),
                    );
                }
                prev = pt;
            }
            let bx = (1.0 - u) * (1.0 - u) * p0.x + 2.0 * (1.0 - u) * u * cx + u * u * p2.x;
            let by = (1.0 - u) * (1.0 - u) * p0.y + 2.0 * (1.0 - u) * u * cy + u * u * p2.y;
            fg.circle_stroke(pos2(bx, by), 22.0, Stroke::new(1.5_f32, ION_TACTICAL_YELLOW));
        }

        // Render active depth layer (reset bridge when leaving Dialogue)
        if self.ion_oneshot.depth != IonDepth::Dialogue {
            self.ion_oneshot.bridge_meta[0] = 0.0;
        }
        match self.ion_oneshot.depth {
            IonDepth::Surface => self.render_ion_oneshot_l0_surface(ctx, screen, dt, &tp),
            IonDepth::Dialogue => self.render_ion_oneshot_l1_dialogue(ctx, screen, dt, &tp),
            IonDepth::MemoryAbyss => self.render_ion_oneshot_l2_memory(ctx, screen, &tp),
            IonDepth::Workshop => self.render_ion_oneshot_l3_workshop(ctx, screen, &tp),
            IonDepth::OpticsCore => self.render_ion_oneshot_l4_core(ctx, screen, &tp),
        }

        // Persistent minimal floating edge chrome + depth ruler + ghost wallpaper dock
        self.render_ion_oneshot_edge_chrome(ctx, screen, &tp);
        self.render_ion_oneshot_depth_ruler(ctx, screen, &tp, cfg.slow_mo);
        self.render_ion_oneshot_ghost_dock(ctx, screen, &tp, cfg.active_pack);
        self.consume_workspace_actions();

        self.sync_visible_ion_tab();
        self.schedule_ion_frame(ctx, full_motion);
    }

    fn schedule_ion_frame(&self, ctx: &egui::Context, full_motion: bool) {
        use crate::frame_scheduler::request_repaint_after_if_visible;
        let ambient = self.pure_wallpaper_mode || self.ion_oneshot.depth == IonDepth::Surface;
        let motion = full_motion && self.ion_oneshot.is_animating();
        if let Some(ms) = crate::ui_preset::repaint_ms(theme::active_ui_preset().profile(), full_motion, ambient, motion) {
            request_repaint_after_if_visible(ctx, Duration::from_millis(ms));
        } else if self.ion_oneshot.file_picker_rx.is_some() {
            request_repaint_after_if_visible(ctx, Duration::from_millis(160));
        }
    }

    // Wheel, keyboard and depth-rail navigation must agree with the legacy
    // tab used by background refresh, keyboard shortcuts and F8.
    fn sync_visible_ion_tab(&mut self) {
        let next = self.ion_oneshot.visible_tab();
        if self.tab == next { return; }
        self.tab = next;
        self.tools_governance_active = self.ion_oneshot.depth == IonDepth::Workshop
            && self.ion_oneshot.workshop_sec == ToolsSubSection::Governance;
        match next {
            WorkspaceTab::Chat => self.chat.ensure_loaded(&self.api),
            WorkspaceTab::Settings => self.settings.ensure_loaded(&self.api),
            WorkspaceTab::Events => self.events.ensure_loaded(&self.api),
            WorkspaceTab::Team => self.fetch_team_view_subtab(self.team_view_tab),
            WorkspaceTab::PluginsHub if !self.tools_governance_active => self.fetch_plugins_hub_subtab(self.plugins_hub_tab),
            _ => {}
        }
    }

    /// Minimal floating corner chrome: invisible top drag strip, top-left Role+Core pill,
    /// top-right `⌘K` / `桌宠` / `仪表` + native `- □ ×` window controls.
    fn render_ion_oneshot_edge_chrome(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        tp: &ThemePalette,
    ) {
        // Invisible top 28px drag strip between left & right capsules
        let drag_rect = Rect::from_min_max(
            pos2(screen.left() + 220.0, screen.top()),
            pos2((screen.right() - 252.0).max(screen.left() + 260.0), screen.top() + 28.0),
        );
        egui::Area::new(Id::new("ion_oneshot_drag_strip"))
            .order(Order::Background)
            .fixed_pos(drag_rect.min)
            .show(ctx, |ui| {
                let (_, resp) = ui.allocate_exact_size(drag_rect.size(), Sense::click_and_drag());
                if resp.double_clicked_by(egui::PointerButton::Primary) {
                    let is_max = ctx.input(|i| i.viewport().maximized.unwrap_or(false));
                    ctx.send_viewport_cmd(ViewportCommand::Maximized(!is_max));
                } else if resp.drag_started_by(egui::PointerButton::Primary) {
                    ctx.send_viewport_cmd(ViewportCommand::StartDrag);
                }
            });

        // Top-left floating Role + Core status capsule
        let role_name = self.current_role_display_name();
        let core_col = if self.online { tp.semantic_ok } else { tp.semantic_err };
        let core_lbl = match (self.online, self.last_latency_ms) {
            (true, Some(ms)) => format!("{ms}ms"),
            (true, None) => "ONLINE".to_string(),
            (false, _) => "OFF".to_string(),
        };
        let mut toggle_role = false;
        let mut open_diag = false;
        egui::Area::new(Id::new("ion_oneshot_edge_left"))
            .order(Order::Foreground)
            .fixed_pos(pos2(screen.left() + 18.0, screen.top() + 10.0))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE.inner_margin(Margin::symmetric(8, 4)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.0;
                        let (av_r, av_resp) = ui.allocate_exact_size(vec2(22.0, 22.0), Sense::click());
                        if let Some(tex) = self
                            .live2d_bank
                            .texture_for_action(Live2DAction::Idle)
                            .map(|h| h.id())
                            .or_else(|| self.v22_tex_cache.load_brand_icon_64(ctx, &self.v22_assets))
                        {
                            crate::ui_assets::paint_rounded_image(
                                ui.painter(),
                                av_r,
                                tex,
                                Rect::from_min_max(pos2(0.0, 0.0), pos2(1.0, 1.0)),
                                6.0,
                                Color32::WHITE,
                            );
                        } else {
                            ui.painter().circle_filled(av_r.center(), 10.0, palette::with_alpha(tp.accent_primary, 72));
                            paint_four_star_vec(ui.painter(), av_r.center(), 5.5, tp.accent_primary);
                        }
                        let name_resp = ui.add(
                            egui::Label::new(
                                crate::ui_kit::bold_text(role_name, 11.8, tp.text_primary),
                            )
                            .sense(Sense::click()),
                        );
                        if av_resp.hovered() || name_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if av_resp.on_hover_text("角色快调（换形象 / 称呼 / 桌宠 / 体征）").clicked()
                            || name_resp.clicked()
                        {
                            toggle_role = true;
                        }
                        self.last_avatar_anchor_rect = Some(av_r.union(name_resp.rect));
                        ui.separator();
                        let (dot_r, dot_resp) = ui.allocate_exact_size(vec2(10.0, 16.0), Sense::click());
                        ui.painter().circle_filled(dot_r.center(), 3.6, core_col);
                        let lbl_resp = ui.add(
                            egui::Label::new(
                                egui::RichText::new(core_lbl)
                                    .size(11.0)
                                    .monospace()
                                    .color(core_col),
                            )
                            .sense(Sense::click()),
                        );
                        if dot_resp.hovered() || lbl_resp.hovered() {
                            ctx.set_cursor_icon(CursorIcon::PointingHand);
                        }
                        if dot_resp.on_hover_text("打开内核诊断总览").clicked()
                            || lbl_resp.on_hover_text("打开内核诊断总览").clicked()
                        {
                            open_diag = true;
                        }
                    });
                });
                ui.painter().set(
                    bg_slot,
                    Shape::Vec(build_tactical_glass_card_shapes(
                        inner.response.rect,
                        tp,
                        [6.0, 2.0, 6.0, 2.0],
                        140,
                        Some(164),
                    )),
                );
            });
        if toggle_role {
            self.role_quick_popover_open = !self.role_quick_popover_open;
        }
        if open_diag {
            self.open_kernel_diagnostics();
        }

        // Top-right floating utility & frameless window controls (`⌘K` / `桌宠` / `仪表` / `- □ ×`)
        let mut open_cmd = false;
        let mut toggle_pet = false;
        let mut toggle_dash = false;
        let pet_on = self.floating_companion_open;
        let dash_on = self.powertools.dashboard_open();
        egui::Area::new(Id::new("ion_oneshot_edge_right"))
            .order(Order::Foreground)
            .anchor(Align2::RIGHT_TOP, vec2(-14.0, 10.0))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE.inner_margin(Margin::symmetric(6, 3)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 4.0;
                        if draw_chamfer_btn(ui, vec2(40.0, 24.0), "命令", false, false, tp)
                            .on_hover_text("灵犀指令板 (Ctrl+K)")
                            .clicked()
                        {
                            open_cmd = true;
                        }
                        if draw_chamfer_btn(ui, vec2(42.0, 24.0), "桌宠", pet_on, false, tp)
                            .on_hover_text("唤出/收起悬浮桌宠 (Ctrl+Shift+C)")
                            .clicked()
                        {
                            toggle_pet = true;
                        }
                        if draw_chamfer_btn(ui, vec2(42.0, 24.0), "仪表", dash_on, false, tp)
                            .on_hover_text("Powertools 仪表盘")
                            .clicked()
                        {
                            toggle_dash = true;
                        }
                        ui.separator();
                        ui.allocate_ui_with_layout(
                            vec2(90.0, 24.0),
                            egui::Layout::right_to_left(Align::Center),
                            |ui| {
                                render_classic_window_controls(ui, ctx, tp);
                            },
                        );
                    });
                });
                ui.painter().set(
                    bg_slot,
                    Shape::Vec(build_tactical_glass_card_shapes(
                        inner.response.rect,
                        tp,
                        [6.0, 2.0, 6.0, 2.0],
                        140,
                        Some(164),
                    )),
                );
            });
        if open_cmd {
            self.open_lingxi_launcher();
        }
        if toggle_pet {
            self.toggle_floating_companion(ctx);
        }
        if toggle_dash {
            self.powertools.toggle_dashboard();
        }
    }

    fn render_ion_oneshot_depth_ruler(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        tp: &ThemePalette,
        slow_mo: bool,
    ) {
        let mut clicked_depth: Option<IonDepth> = None;
        let x = screen.left() + 20.0;
        let step_y = 58.0_f32;
        let ruler_h = step_y * (DEPTH_COUNT - 1) as f32 + 28.0;
        let y = (screen.center().y - ruler_h * 0.5).max(screen.top() + 58.0);
        let ruler_rect = Rect::from_min_size(pos2(x - 10.0, y - 10.0), vec2(128.0, ruler_h + 64.0));
        let hovered_ruler = ctx
            .input(|i| i.pointer.hover_pos())
            .map(|p| ruler_rect.contains(p))
            .unwrap_or(false);
        let show_labels = (self.ion_oneshot.depth == IonDepth::Surface
            && self.ion_oneshot.surface_view == IonSurfaceView::PureSea)
            || hovered_ruler;

        egui::Area::new(Id::new("ion_oneshot_depth_ruler"))
            .order(Order::Foreground)
            .fixed_pos(pos2(x, y))
            .show(ctx, |ui| {
                let (track_r, _) = ui.allocate_exact_size(vec2(26.0, ruler_h), Sense::hover());
                let p = ui.painter().clone();
                let line_x = track_r.left() + 11.0;
                p.line_segment(
                    [pos2(line_x, track_r.top() + 12.0), pos2(line_x, track_r.bottom() - 12.0)],
                    Stroke::new(1.5_f32, palette::with_alpha(tp.accent_primary, 130)),
                );
                let active_y = track_r.top() + 14.0 + self.ion_oneshot.depth_z * step_y;
                p.circle_filled(
                    pos2(line_x, active_y),
                    9.0,
                    palette::with_alpha(ION_TACTICAL_YELLOW, 90),
                );
                p.circle_filled(pos2(line_x, active_y), 5.0, ION_TACTICAL_YELLOW);

                for (i, d) in IonDepth::ALL.iter().enumerate() {
                    let ny = track_r.top() + 14.0 + i as f32 * step_y;
                    let nr = Rect::from_center_size(pos2(line_x, ny), vec2(26.0, 26.0));
                    let resp = ui.interact(nr, Id::new(("ion_dr_node", i)), Sense::click());
                    if resp.hovered() {
                        ctx.set_cursor_icon(CursorIcon::PointingHand);
                    }
                    let is_act = *d == self.ion_oneshot.depth;
                    p.circle_stroke(
                        pos2(line_x, ny),
                        if is_act { 7.5 } else { 4.8 },
                        Stroke::new(
                            if is_act { 1.6_f32 } else { 1.0_f32 },
                            if is_act {
                                ION_TACTICAL_YELLOW
                            } else {
                                palette::with_alpha(tp.accent_primary, 165)
                            },
                        ),
                    );
                    if show_labels {
                        let tcol = if is_act {
                            if tp.is_light {
                                Color32::from_rgb(0x9C, 0x7A, 0x00)
                            } else {
                                ION_TACTICAL_YELLOW
                            }
                        } else {
                            tp.text_primary
                        };
                        let label_pos = pos2(line_x + 26.0, ny);
                        let galley = p.layout_no_wrap(
                            d.label_zh().to_string(),
                            FontId::monospace(11.0),
                            tcol,
                        );
                        let pill_r = Rect::from_min_size(
                            pos2(label_pos.x - 5.0, label_pos.y - galley.size().y * 0.5 - 2.0),
                            galley.size() + vec2(10.0, 4.0),
                        );
                        let pill_bg = if tp.is_light {
                            Color32::from_rgba_unmultiplied(0xF6, 0xFA, 0xFE, 210)
                        } else {
                            Color32::from_rgba_unmultiplied(0x06, 0x13, 0x26, 188)
                        };
                        p.rect_filled(pill_r, CornerRadius::same(3), pill_bg);
                        p.galley(
                            pos2(label_pos.x, label_pos.y - galley.size().y * 0.5),
                            galley,
                            tcol,
                        );
                    }
                    if resp.clicked() {
                        clicked_depth = Some(*d);
                    }
                }

                ui.add_space(6.0);
                let (dr, _) = ui.allocate_exact_size(vec2(52.0, 20.0), Sense::hover());
                let d_bg = if tp.is_light {
                    Color32::from_rgba_unmultiplied(0xF6, 0xFA, 0xFE, 224)
                } else {
                    Color32::from_rgba_unmultiplied(0x06, 0x13, 0x26, 206)
                };
                p.rect_filled(dr, CornerRadius::same(2), d_bg);
                p.rect_stroke(
                    dr,
                    CornerRadius::same(2),
                    Stroke::new(0.8_f32, palette::with_alpha(tp.accent_primary, 130)),
                    StrokeKind::Inside,
                );
                p.text(
                    dr.center(),
                    Align2::CENTER_CENTER,
                    format!("{:04}m", self.ion_oneshot.depth.meters().abs()),
                    FontId::monospace(11.0),
                    tp.accent_primary,
                );
                if slow_mo {
                    let (sr, _) = ui.allocate_exact_size(vec2(42.0, 18.0), Sense::hover());
                    p.rect_filled(sr, CornerRadius::same(2), ION_TACTICAL_YELLOW);
                    p.text(
                        sr.center(),
                        Align2::CENTER_CENTER,
                        "0.35×",
                        FontId::monospace(11.0),
                        ION_TACTICAL_INK,
                    );
                }
            });

        if let Some(d) = clicked_depth {
            self.ion_oneshot.set_depth(d, false);
        }
    }

    fn render_ion_oneshot_ghost_dock(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        tp: &ThemePalette,
        pack: IonWallpaperPack,
    ) {
        let mut pick: Option<(IonWallpaperPack, usize, [f32; 2])> = None;
        let mut next_uv: Option<[f32; 2]> = None;
        let mut toggle_theme = false;
        let mut enter_pure = false;

        let dock_h = 356.0_f32;
        let dock_x = (screen.right() - 48.0).max(screen.left() + 8.0);
        let dock_y = ((screen.height() - dock_h) * 0.50)
            .clamp(56.0, (screen.height() - dock_h - 32.0).max(56.0));
        let dock_rect_est =
            Rect::from_min_size(pos2(dock_x - 6.0, dock_y - 6.0), vec2(48.0, dock_h + 12.0));
        let hovered = ctx
            .input(|i| i.pointer.hover_pos())
            .map(|p| dock_rect_est.contains(p))
            .unwrap_or(false);
        let alpha_mul = if hovered {
            1.0_f32
        } else if tp.is_light {
            0.78_f32
        } else {
            0.56_f32
        };
        let gold_accent = if tp.is_light {
            Color32::from_rgb(0x9C, 0x7A, 0x00)
        } else {
            ION_TACTICAL_YELLOW
        };

        egui::Area::new(Id::new("ion_oneshot_ghost_dock"))
            .order(Order::Foreground)
            .fixed_pos(pos2(dock_x, dock_y))
            .show(ctx, |ui| {
                let bg_slot = ui.painter().add(Shape::Noop);
                let inner = Frame::NONE.inner_margin(Margin::symmetric(5, 8)).show(ui, |ui| {
                    ui.vertical_centered(|ui| {
                        ui.spacing_mut().item_spacing.y = 3.0;
                        let (bar_r, _) = ui.allocate_exact_size(vec2(18.0, 2.5), Sense::hover());
                        ui.painter().rect_filled(
                            bar_r,
                            CornerRadius::same(1),
                            palette::with_alpha(gold_accent, (255.0 * alpha_mul) as u8),
                        );

                        let cfg = active_ion_optics_config();
                        let (count, cur_idx) = match pack {
                            IonWallpaperPack::Ion8 => {
                                (ION_WALLPAPER_GALLERY.len(), cfg.wallpaper_index)
                            }
                            IonWallpaperPack::P3r => (
                                self.p3r_wallpapers.entries().len().min(10),
                                self.ion_oneshot.active_p3r_idx,
                            ),
                            IonWallpaperPack::Custom => (
                                self.ion_oneshot.custom_wallpapers.len().min(10),
                                self.ion_oneshot.active_custom_idx,
                            ),
                        };
                        for i in 0..count {
                            let (col_rgb, tip) = match pack {
                                IonWallpaperPack::Ion8 => {
                                    let e = &ION_WALLPAPER_GALLERY[i];
                                    (e.accent_rgb, format!("{} {}", e.code, e.title_zh))
                                }
                                IonWallpaperPack::P3r => {
                                    let e = &self.p3r_wallpapers.entries()[i];
                                    (e.accent_rgb, format!("P3R · {}", e.character_name_zh))
                                }
                                IonWallpaperPack::Custom => {
                                    let e = &self.ion_oneshot.custom_wallpapers[i];
                                    (e.accent_rgb, format!("{} {}", e.code, e.title))
                                }
                            };
                            let col = Color32::from_rgb(col_rgb[0], col_rgb[1], col_rgb[2]);
                            let (r, resp) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::click());
                            if resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if i == cur_idx {
                                ui.painter().circle_stroke(
                                    r.center(),
                                    7.5,
                                    Stroke::new(
                                        1.4_f32,
                                        palette::with_alpha(
                                            gold_accent,
                                            (255.0 * alpha_mul) as u8,
                                        ),
                                    ),
                                );
                            }
                            ui.painter().circle_filled(
                                r.center(),
                                if resp.hovered() { 5.8 } else { 4.3 },
                                palette::with_alpha(col, (235.0 * alpha_mul) as u8),
                            );
                            if resp.on_hover_text(tip).clicked() {
                                pick = Some((pack, i, to_aspect(r.center(), screen)));
                            }
                        }

                        let (sep_r, _) = ui.allocate_exact_size(vec2(16.0, 4.0), Sense::hover());
                        ui.painter().line_segment(
                            [
                                pos2(sep_r.left(), sep_r.center().y),
                                pos2(sep_r.right(), sep_r.center().y),
                            ],
                            Stroke::new(
                                1.0_f32,
                                palette::with_alpha(tp.accent_primary, (140.0 * alpha_mul) as u8),
                            ),
                        );

                        for (symbol, tip, tag) in [
                            (crate::ui_kit::IconKind::RefreshSync, "下一张壁纸（双纹理棱镜水波）", 0u8),
                            (crate::ui_kit::IconKind::MoonGlass, "切换深海 / 瓷白白昼协议", 1u8),
                            (crate::ui_kit::IconKind::Sparkles, "纯赏壁纸模式（Esc 恢复）", 2u8),
                        ] {
                            let (br, resp) = ui.allocate_exact_size(vec2(28.0, 24.0), Sense::click());
                            if resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            let icon_col = palette::with_alpha(
                                if resp.hovered() {
                                    ION_TACTICAL_YELLOW
                                } else {
                                    tp.text_primary
                                },
                                (255.0 * alpha_mul) as u8,
                            );
                            crate::ui_kit::paint_icon(
                                ui.painter(), br.center(), 15.0, symbol, icon_col, 0.0,
                            );
                            if resp.on_hover_text(tip).clicked() {
                                match tag {
                                    0 => next_uv = Some(to_aspect(br.center(), screen)),
                                    1 => toggle_theme = true,
                                    _ => enter_pure = true,
                                }
                            }
                        }
                    });
                });
                let dr = inner.response.rect;
                let fill = if tp.is_light {
                    Color32::from_rgba_unmultiplied(0xF6, 0xFA, 0xFE, (215.0 * alpha_mul) as u8)
                } else {
                    Color32::from_rgba_unmultiplied(0x06, 0x13, 0x26, (190.0 * alpha_mul) as u8)
                };
                ui.painter()
                    .set(bg_slot, Shape::rect_filled(dr, CornerRadius::same(6), fill));
                ui.painter().rect_stroke(
                    dr,
                    CornerRadius::same(6),
                    Stroke::new(
                        0.9_f32,
                        palette::with_alpha(tp.accent_primary, (130.0 * alpha_mul) as u8),
                    ),
                    StrokeKind::Inside,
                );
            });

        if let Some((p, i, uv)) = pick {
            self.ion_oneshot_select_pack_item(p, i, uv);
        } else if let Some(uv) = next_uv {
            let cur = match pack {
                IonWallpaperPack::Ion8 => active_ion_optics_config().wallpaper_index,
                IonWallpaperPack::P3r => self.ion_oneshot.active_p3r_idx,
                IonWallpaperPack::Custom => self.ion_oneshot.active_custom_idx,
            };
            self.ion_oneshot_select_pack_item(pack, cur + 1, uv);
        } else if toggle_theme {
            let mut cfg = active_ion_optics_config();
            cfg.light_mode = !cfg.light_mode;
            set_active_ion_optics_config(cfg);
            self.show_toast(
                if cfg.light_mode {
                    "已切换瓷白白昼光学协议"
                } else {
                    "已切回深海曜石光学协议"
                },
                true,
            );
        } else if enter_pure {
            self.pure_wallpaper_mode = true;
        }
    }

    fn build_stage_telemetry_context(&self) -> (Option<String>, Option<String>) {
        let is_raw_ptr_str = |s: &str| {
            let t = s.trim();
            t.is_empty()
                || t.starts_with("v4log:")
                || t.starts_with("log:")
                || t.starts_with("sess:")
                || t.starts_with("Created At:")
                || t.starts_with("Completed At:")
                || t.starts_with("[结果]")
                || t.contains("#seq=")
        };
        let hmm_top_owned: Option<String> = self
            .extract_hmm_top_title()
            .filter(|t| !is_raw_ptr_str(t))
            .map(|s| s.to_string());
        let latest_note_owned: Option<String> = self
            .panels
            .ledger_items
            .iter()
            .map(|it| it.text.trim())
            .find(|t| !is_raw_ptr_str(t))
            .map(|t| t.to_string())
            .or_else(|| hmm_top_owned.clone());
        (hmm_top_owned, latest_note_owned)
    }

    /// Depth 0 · `0m 净海`: Pure 4K Sea | Full Live2D Stage | System Vitals
    fn render_ion_oneshot_l0_surface(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        dt: f32,
        tp: &ThemePalette,
    ) {
        // Subtle ghost-hover top-center mode strip (quiet on 0m PureSea, crisp on hover or Live2D/Vital)
        let mut next_view: Option<IonSurfaceView> = None;
        let top_bar_est = Rect::from_center_size(pos2(screen.center().x, screen.top() + 25.0), vec2(290.0, 42.0));
        let top_bar_hov = ctx
            .input(|i| i.pointer.hover_pos())
            .map(|p| top_bar_est.contains(p))
            .unwrap_or(false);
        let strip_opacity = if self.ion_oneshot.surface_view != IonSurfaceView::PureSea || top_bar_hov {
            1.0_f32
        } else {
            0.86_f32
        };
        egui::Area::new(Id::new("ion_oneshot_l0_tabs"))
            .order(Order::Foreground)
            .anchor(Align2::CENTER_TOP, vec2(0.0, 12.0))
            .show(ctx, |ui| {
                ui.set_opacity(strip_opacity);
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (v, lbl, w) in [
                        (IonSurfaceView::PureSea, "0m 净海原画", 92.0),
                        (IonSurfaceView::Live2D, "Live2D 舞台", 92.0),
                        (IonSurfaceView::Vital, "系统体征", 78.0),
                    ] {
                        if draw_chamfer_btn(
                            ui,
                            vec2(w, 26.0),
                            lbl,
                            self.ion_oneshot.surface_view == v,
                            false,
                            tp,
                        )
                        .clicked()
                        {
                            next_view = Some(v);
                        }
                    }
                });
            });
        if let Some(v) = next_view {
            self.ion_oneshot.surface_view = v;
            if v == IonSurfaceView::Vital {
                self.stage_sub_tab = StageSubTab::Vital;
                self.fetch_stage_subtab(StageSubTab::Vital);
            } else if v == IonSurfaceView::Live2D {
                self.stage_sub_tab = StageSubTab::Live2D;
            }
        }

        match self.ion_oneshot.surface_view {
            IonSurfaceView::PureSea => {
                let cap_w = 496.0_f32.min((screen.width() - 140.0).max(260.0));
                let cap_pos = pos2(screen.left() + 96.0, screen.bottom() - 88.0);
                let mut send_msg: Option<(String, Pos2)> = None;

                egui::Area::new(Id::new("ion_oneshot_l0_capsule"))
                    .order(Order::Middle)
                    .fixed_pos(cap_pos)
                    .show(ctx, |ui| {
                        let bg_slot = ui.painter().add(Shape::Noop);
                        let inner =
                            Frame::NONE
                                .inner_margin(Margin::symmetric(12, 8))
                                .show(ui, |ui| {
                                    ui.set_width(cap_w);
                                    ui.horizontal(|ui| {
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let (vr, _) =
                                            ui.allocate_exact_size(vec2(20.0, 18.0), Sense::hover());
                                        for k in 0..5 {
                                            let h = 6.0
                                                + 7.0
                                                    * (0.5
                                                        + 0.5
                                                            * (self.elapsed * 4.5 + k as f32 * 0.9)
                                                                .sin());
                                            let bx = vr.left() + k as f32 * 4.0;
                                            ui.painter().rect_filled(
                                                Rect::from_center_size(
                                                    pos2(bx + 1.5, vr.center().y),
                                                    vec2(2.4, h),
                                                ),
                                                CornerRadius::same(1),
                                                tp.accent_primary,
                                            );
                                        }
                                        let te = ui.add(
                                            egui::TextEdit::singleline(&mut self.ion_oneshot.l0_draft)
                                                .desired_width((cap_w - 116.0).max(120.0))
                                                .frame(false)
                                                .hint_text("发往星海… 按 Enter 发射水珠潜入对话舱"),
                                        );
                                        let enter_hit = te.lost_focus()
                                            && ui.input(|i| i.key_pressed(Key::Enter));
                                        let btn = draw_chamfer_btn(
                                            ui,
                                            vec2(66.0, 30.0),
                                            "发送",
                                            true,
                                            false,
                                            tp,
                                        );
                                        if btn.clicked() || enter_hit {
                                            let txt = std::mem::take(&mut self.ion_oneshot.l0_draft);
                                            send_msg = Some((txt, btn.rect.center()));
                                        }
                                    });
                                });
                        ui.painter().set(
                            bg_slot,
                            Shape::Vec(build_tactical_glass_card_shapes(
                                inner.response.rect,
                                tp,
                                [10.0, 2.0, 10.0, 2.0],
                                170,
                                Some(166),
                            )),
                        );
                        ui.add_space(5.0);
                        Frame::NONE
                            .fill(if tp.is_light {
                                Color32::from_rgba_unmultiplied(0xF6, 0xFA, 0xFE, 214)
                            } else {
                                Color32::from_rgba_unmultiplied(0x06, 0x13, 0x26, 196)
                            })
                            .corner_radius(CornerRadius::same(4))
                            .inner_margin(Margin::symmetric(8, 3))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(
                                        "滚轮下潜至对话舱 · 上下键切换深度 · S 慢镜",
                                    )
                                    .size(11.0)
                                    .monospace()
                                    .color(if tp.is_light {
                                        Color32::from_rgb(0x1B, 0x35, 0x54)
                                    } else {
                                        Color32::from_rgba_unmultiplied(0xE2, 0xF1, 0xFF, 240)
                                    }),
                                );
                            });
                    });

                if let Some((txt, from_pos)) = send_msg {
                    let trimmed = if txt.trim().is_empty() {
                        "把星潮的光折进下一段对话吧".to_string()
                    } else {
                        txt
                    };
                    self.ion_oneshot.set_depth(IonDepth::Dialogue, false);
                    self.ion_oneshot.launch_flight_droplet(
                        from_pos,
                        pos2(screen.left() + 340.0, screen.center().y + 180.0),
                    );
                    self.chat.send_user_message(&self.api, trimmed);
                }
            }
            IonSurfaceView::Live2D => {
                let stage_rect = shell_bounds(screen);
                self.ensure_stage_assets_loaded(ctx);
                let frame_id = ctx.cumulative_pass_nr();
                let memory_entries = self.extract_ledger_total().unwrap_or(0);
                let watermark_pct = self
                    .status
                    .as_ref()
                    .and_then(|s| s.watermarks.as_ref())
                    .and_then(|w| w.lead.as_ref())
                    .and_then(|l| l.pct)
                    .map(|p| p as f32);
                let cache_hit_pct = self
                    .chat
                    .sampled_cache_snapshot()
                    .map(|c| (c.cache_hit_ratio.unwrap_or(c.prefix_match_ratio) * 100.0) as f32);
                let active_swarms = self
                    .panels
                    .team_instances
                    .iter()
                    .filter(|it| it.status.eq_ignore_ascii_case("running"))
                    .count();
                let (federation_online, federation_peers) = self
                    .health
                    .as_ref()
                    .and_then(|h| h.federation.as_ref())
                    .map(|f| (f.online, f.peers))
                    .unwrap_or_else(|| {
                        let online = self
                            .panels
                            .fed_peers
                            .iter()
                            .filter(|p| p.status.eq_ignore_ascii_case("online"))
                            .count() as u64;
                        (online, self.panels.fed_peers.len() as u64)
                    });
                let kernel_ready = self
                    .health
                    .as_ref()
                    .and_then(|h| h.kernel.as_ref())
                    .is_some_and(|k| k.ready);
                let kernel_rows = self
                    .health
                    .as_ref()
                    .and_then(|h| h.kernel.as_ref())
                    .and_then(|k| k.rows)
                    .unwrap_or(0);
                let (hmm_top_owned, latest_note_owned) = self.build_stage_telemetry_context();
                let active_session_title = self
                    .chat
                    .selected_session_id
                    .as_deref()
                    .and_then(|sid| {
                        self.chat
                            .sessions
                            .iter()
                            .find(|s| s.id == sid)
                            .and_then(|s| s.title.as_deref())
                    });
                let telem = StageTelemetryContext {
                    core_online: self.online,
                    latency_ms: self.last_latency_ms,
                    session_count: self.chat.sessions.len(),
                    memory_entries,
                    active_swarms,
                    watermark_pct,
                    cache_hit_pct,
                    health: self.health.as_ref(),
                    status: self.status.as_ref(),
                    harnesses: self.harnesses.as_ref(),
                    federation_online,
                    federation_peers,
                    kernel_ready,
                    kernel_rows,
                    hmm_top_title: hmm_top_owned.as_deref(),
                    latest_note_preview: latest_note_owned.as_deref(),
                    active_session_title,
                };
                let mut deck_act_out = None;
                egui::Area::new(Id::new("ion_oneshot_l0_live2d"))
                    .order(Order::Middle)
                    .fixed_pos(stage_rect.min)
                    .show(ctx, |ui| {
                        ui.set_min_size(stage_rect.size());
                        ui.set_max_size(stage_rect.size());
                        let (act_opt, deck_act) = render_live2d_stage_v24(
                            ui,
                            &mut self.live2d_state,
                            &mut self.live2d_bank,
                            self.elapsed,
                            dt,
                            self.focused_dim,
                            Some(&mut self.soulrig),
                            Some(&mut self.stage_ctrl),
                            frame_id,
                            &telem,
                            None,
                        );
                        if let Some(act) = act_opt {
                            if self.live2d_state.action != act {
                                self.live2d_state.set_action(act);
                            }
                        }
                        deck_act_out = deck_act;
                    });
                let _ = self.render_floating_layer_dock(ctx, stage_rect);
                self.render_focused_layer_modal(ctx, stage_rect);
                if let Some(deck_act) = deck_act_out {
                    match deck_act {
                        StageDeckAction::OpenKernelDiag => self.open_kernel_diagnostics(),
                        StageDeckAction::GoTab(StageDeckTabTarget::Chat) => {
                            self.ion_oneshot.set_depth(IonDepth::Dialogue, false);
                        }
                        StageDeckAction::GoTab(StageDeckTabTarget::Team) => {
                            self.ion_oneshot.workshop_sec = ToolsSubSection::Collaboration;
                            self.select_tools_sub_section(ToolsSubSection::Collaboration);
                            self.ion_oneshot.set_depth(IonDepth::Workshop, false);
                        }
                        StageDeckAction::GoTab(StageDeckTabTarget::Echo) => {
                            self.memory_view_tab = MemoryViewTab::Echo;
                            self.ion_oneshot.memory_view = IonMemoryView::EchoHub;
                            self.fetch_memory_view_subtab(MemoryViewTab::Echo);
                            self.ion_oneshot.set_depth(IonDepth::MemoryAbyss, false);
                        }
                        StageDeckAction::TriggerVoiceTest => {
                            if self.soulrig.is_voice_playing() {
                                self.soulrig.stop_audio();
                                self.show_toast("已停止试声播报", true);
                            } else if let Err(err) = self.soulrig.start_voice_test(None) {
                                self.show_toast(format!("试声启动失败：{err}"), false);
                            }
                        }
                    }
                }
            }
            IonSurfaceView::Vital => {
                let shell = shell_bounds(screen);
                let api = &self.api;
                let panels = &mut self.panels;
                let online = self.online;
                let last_latency_ms = self.last_latency_ms;
                let latency_history = &self.latency_history;
                let health = self.health.as_ref();
                let status = self.status.as_ref();
                let harnesses = self.harnesses.as_ref();
                let elapsed = self.elapsed;
                render_clamped_panel_shell(
                    ctx,
                    "ion_oneshot_l0_vital",
                    shell,
                    "0m",
                    "系统体征与宿主遥测",
                    "VITAL · LIVE",
                    tp,
                    |ui| {
                        render_vital_panel_with_state(
                            ui,
                            api,
                            panels,
                            online,
                            last_latency_ms,
                            latency_history,
                            health,
                            status,
                            harnesses,
                            elapsed,
                        );
                    },
                );
            }
        }
    }

    /// Depth 1 · `-120m 对话`: Real full-featured Chat Workspace + Magnetic Satellite Bridge!
    fn render_ion_oneshot_l1_dialogue(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        dt: f32,
        tp: &ThemePalette,
    ) {
        let wide = self.ion_oneshot.chat_expanded
            || self.chat.left_rail_open
            || self.chat.inspector_is_visible();
        let avail_w = (screen.width() - 166.0).max(460.0);
        let cr_w = if wide {
            avail_w.min(1260.0)
        } else {
            560.0_f32.min(avail_w)
        };
        let cr_h = (screen.height() - 118.0).max(400.0);
        let cr_pos = pos2(screen.left() + 98.0, screen.top() + 86.0);
        let cr_rect = Rect::from_min_size(cr_pos, vec2(cr_w, cr_h));

        // Top launcher pills for satellites & full workspace columns
        egui::Area::new(Id::new("ion_oneshot_l1_launchers"))
            .order(Order::Foreground)
            .fixed_pos(pos2(cr_pos.x, cr_pos.y - 34.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if draw_chamfer_btn(
                        ui,
                        vec2(106.0, 26.0),
                        "记忆晶核岛",
                        self.ion_oneshot.echo_sat_visible,
                        false,
                        tp,
                    )
                    .clicked()
                    {
                        self.ion_oneshot.echo_sat_visible = !self.ion_oneshot.echo_sat_visible;
                    }
                    if draw_chamfer_btn(
                        ui,
                        vec2(86.0, 26.0),
                        "胶片岛",
                        self.ion_oneshot.gal_sat_visible,
                        false,
                        tp,
                    )
                    .clicked()
                    {
                        self.ion_oneshot.gal_sat_visible = !self.ion_oneshot.gal_sat_visible;
                    }
                    if draw_chamfer_btn(
                        ui,
                        vec2(82.0, 26.0),
                        "« 会话轨",
                        self.chat.left_rail_open,
                        false,
                        tp,
                    )
                    .clicked()
                    {
                        self.chat.toggle_left_rail();
                        self.chat.narrow_page = crate::workspace::NarrowWorkspacePage::Chat;
                    }
                    if draw_chamfer_btn(
                        ui,
                        vec2(88.0, 26.0),
                        "» 右翼检视",
                        self.chat.inspector.open,
                        false,
                        tp,
                    )
                    .clicked()
                    {
                        self.chat.inspector.open = !self.chat.inspector.open;
                        self.chat.narrow_page = crate::workspace::NarrowWorkspacePage::Chat;
                    }
                    let exp_lbl = if self.ion_oneshot.chat_expanded {
                        "磁吸紧凑舱"
                    } else {
                        "展开宽舱"
                    };
                    if draw_chamfer_btn(
                        ui,
                        vec2(98.0, 26.0),
                        exp_lbl,
                        self.ion_oneshot.chat_expanded,
                        false,
                        tp,
                    )
                    .clicked()
                    {
                        self.ion_oneshot.chat_expanded = !self.ion_oneshot.chat_expanded;
                        if !self.ion_oneshot.chat_expanded {
                            self.chat.left_rail_open = false;
                            self.chat.inspector.open = false;
                        }
                    }
                });
            });

        // Primary Chat Island wrapping the REAL `render_chat_panel_with_companion`
        let frame_id = ctx.cumulative_pass_nr();
        let need_chat_stage = !self.low_power_lite_mode
            && self.chat.inspector_is_visible()
            && self.chat.inspector.active_tab
                == crate::workspace::right_inspector::InspectorTab::SoulRig;
        if need_chat_stage {
            self.ensure_stage_assets_loaded(ctx);
        }
        self.live2d_state.elapsed = self.elapsed;
        sync_v452_cross_module_links(
            &mut self.panels,
            &mut self.chat.inspector,
            &mut self.governance_panel,
            &mut self.last_synced_ledger_view,
        );

        egui::Area::new(Id::new("ion_oneshot_l1_chat_island"))
            .order(Order::Middle)
            .fixed_pos(cr_pos)
            .show(ctx, |ui| {
                draw_tactical_glass_card(ui.painter(), cr_rect, tp, [14.0, 3.0, 14.0, 3.0], 180);
                draw_hazard_header_strip(ui.painter(), cr_rect, "-120m", "浅海对话舱", "ONE-SHOT · GL 3.3", tp);
                let inner = Rect::from_min_max(
                    pos2(cr_rect.left() + 10.0, cr_rect.top() + 34.0),
                    pos2(cr_rect.right() - 10.0, cr_rect.bottom() - 10.0),
                );
                let _ = ui.allocate_exact_size(cr_rect.size(), Sense::hover());
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(inner).layout(egui::Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_clip_rect(inner);
                        let comp = ChatCompanionContext {
                            live2d: &mut self.live2d_state,
                            live2d_bank: &self.live2d_bank,
                            soulrig: &mut self.soulrig,
                            stage_ctrl: Some(&mut self.stage_ctrl),
                            powertools: Some(&mut self.powertools),
                            frame_id,
                            dt,
                            floating_open: self.floating_companion_open,
                        };
                        render_chat_panel_with_companion(
                            ui,
                            &self.api,
                            &mut self.chat,
                            self.health.as_ref(),
                            self.status.as_ref(),
                            self.elapsed,
                            Some(comp),
                        );
                    },
                );
            });

        // Magnetic Satellite Islands only show in compact mode (or when user keeps space clear)
        self.ion_oneshot.bridge_meta[0] = 0.0;
        let show_sats = !wide && (screen.right() - cr_rect.right()) > 240.0;
        if show_sats && self.ion_oneshot.echo_sat_visible {
            let default_pos = pos2(cr_rect.right() + 66.0, cr_rect.center().y - 18.0);
            let mut pos = self.ion_oneshot.echo_sat_pos.unwrap_or(default_pos);
            let sat_w = 258.0_f32;
            let sat_h = 186.0_f32;
            pos.x = pos.x.clamp(screen.left() + 88.0, (screen.right() - sat_w - 52.0).max(screen.left() + 88.0));
            pos.y = pos.y.clamp(screen.top() + 54.0, (screen.bottom() - sat_h - 30.0).max(screen.top() + 54.0));
            let sat_rect = Rect::from_min_size(pos, vec2(sat_w, sat_h));
            let gap = pos.x - cr_rect.right();
            let fused = gap >= -6.0 && gap < 86.0;
            if gap >= -6.0 && gap < 124.0 {
                let t_gap = ((124.0 - gap) / 88.0).clamp(0.0, 1.0);
                let cy = (cr_rect.top().max(sat_rect.top()) + cr_rect.bottom().min(sat_rect.bottom()))
                    * 0.5;
                let a = to_aspect(pos2(cr_rect.right() - 1.0, cy), screen);
                let b = to_aspect(pos2(sat_rect.left() + 1.0, cy), screen);
                self.ion_oneshot.bridge_seg = [a[0], a[1], b[0], b[1]];
                self.ion_oneshot.bridge_meta = [
                    if fused { 1.0 } else { 0.35 + 0.45 * t_gap },
                    if fused {
                        0.014 + 0.006 * t_gap
                    } else {
                        0.008 + 0.005 * t_gap
                    },
                ];
                let bp = ctx.layer_painter(egui::LayerId::new(
                    Order::Middle,
                    Id::new("ion_os_bridge_svg"),
                ));
                let tick_col = if tp.is_light {
                    Color32::from_rgba_unmultiplied(10, 48, 92, 160)
                } else {
                    Color32::from_rgba_unmultiplied(230, 246, 255, 175)
                };
                let gold_col = if tp.is_light {
                    Color32::from_rgb(156, 122, 0)
                } else {
                    ION_TACTICAL_YELLOW
                };
                let x1 = cr_rect.right();
                let x2 = sat_rect.left();
                let mx = (x1 + x2) * 0.5;
                let hh = 28.0_f32;
                bp.line_segment([pos2(x1 - 4.0, cy - hh), pos2(x1, cy - hh)], Stroke::new(0.9_f32, tick_col));
                bp.line_segment([pos2(x1, cy - hh), pos2(x1, cy + hh)], Stroke::new(0.9_f32, tick_col));
                bp.line_segment([pos2(x1, cy + hh), pos2(x1 - 4.0, cy + hh)], Stroke::new(0.9_f32, tick_col));
                bp.line_segment([pos2(x2 + 4.0, cy - hh), pos2(x2, cy - hh)], Stroke::new(0.9_f32, tick_col));
                bp.line_segment([pos2(x2, cy - hh), pos2(x2, cy + hh)], Stroke::new(0.9_f32, tick_col));
                bp.line_segment([pos2(x2, cy + hh), pos2(x2 + 4.0, cy + hh)], Stroke::new(0.9_f32, tick_col));
                bp.add(Shape::convex_polygon(
                    vec![
                        pos2(mx, cy - 4.0),
                        pos2(mx + 4.0, cy),
                        pos2(mx, cy + 4.0),
                        pos2(mx - 4.0, cy),
                    ],
                    Color32::TRANSPARENT,
                    Stroke::new(1.1_f32, gold_col),
                ));
                bp.circle_filled(pos2(x1, cy), 1.9, gold_col);
                bp.circle_filled(pos2(x2, cy), 1.9, gold_col);
            }

            let core_str = if self.online { "ONLINE" } else { "OFFLINE" };
            let sess_cnt = if self.chat.sessions_loaded_once {
                self.chat.sessions.len().to_string()
            } else if self.chat.sessions_error.is_some() {
                "读取失败".into()
            } else {
                "待检测".into()
            };
            let ledger_cnt = self.extract_ledger_total().map(|n| n.to_string())
                .unwrap_or_else(|| "待检测".into());
            let mut jump_memory = false;
            egui::Area::new(Id::new("ion_oneshot_echo_sat"))
                .order(Order::Foreground)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    let _ = ui.allocate_exact_size(sat_rect.size(), Sense::hover());
                    draw_tactical_glass_card(
                        ui.painter(),
                        sat_rect,
                        tp,
                        [10.0, 2.0, 10.0, 2.0],
                        if fused { 225 } else { 160 },
                    );
                    draw_hazard_header_strip(ui.painter(), sat_rect, "02", "ECHO 记忆晶核岛", "DRAG", tp);
                    let hdr_rect = Rect::from_min_size(sat_rect.min, vec2(sat_w, 28.0));
                    let drag_r = ui.interact(hdr_rect, Id::new("ion_echo_sat_drag"), Sense::drag());
                    if drag_r.hovered() {
                        ctx.set_cursor_icon(CursorIcon::Grab);
                    }
                    if drag_r.dragged() {
                        pos += drag_r.drag_delta();
                        pos.x = pos.x.clamp(screen.left() + 88.0, (screen.right() - sat_w - 52.0).max(screen.left() + 88.0));
                        pos.y = pos.y.clamp(screen.top() + 54.0, (screen.bottom() - sat_h - 30.0).max(screen.top() + 54.0));
                    }
                    let sat_inner = Rect::from_min_max(
                        pos2(sat_rect.left() + 10.0, sat_rect.top() + 36.0),
                        pos2(sat_rect.right() - 10.0, sat_rect.bottom() - 8.0),
                    );
                    ui.allocate_new_ui(
                        egui::UiBuilder::new().max_rect(sat_inner).layout(egui::Layout::top_down(Align::Min)),
                        |ui| {
                            ui.set_clip_rect(sat_inner);
                            let st_txt = if fused {
                                "水晶折射液桥 · 已磁吸"
                            } else {
                                "靠近左侧 86px 触发液桥"
                            };
                        Frame::NONE
                            .fill(if tp.is_light {
                                Color32::from_rgba_unmultiplied(0xFF, 0xF3, 0xC4, 232)
                            } else {
                                Color32::from_rgba_unmultiplied(0x0B, 0x1E, 0x36, 224)
                            })
                            .stroke(Stroke::new(0.8_f32, palette::with_alpha(ION_TACTICAL_YELLOW, 150)))
                            .inner_margin(Margin::symmetric(6, 4))
                            .show(ui, |ui| {
                                ui.label(
                                    egui::RichText::new(st_txt)
                                        .size(11.0)
                                        .monospace()
                                        .color(if tp.is_light {
                                            Color32::from_rgb(0x7A, 0x5C, 0x00)
                                        } else {
                                            ION_TACTICAL_YELLOW
                                        }),
                                );
                            });
                        ui.add_space(8.0);
                        for (lbl, val, col) in [
                            ("Core 状态", core_str.to_string(), if self.online { tp.semantic_ok } else { tp.semantic_warn }),
                            ("已载入会话", sess_cnt.clone(), tp.accent_primary),
                            ("手账条目", ledger_cnt.clone(), ION_TACTICAL_YELLOW),
                        ] {
                            ui.horizontal(|ui| {
                                ui.label(egui::RichText::new(lbl).size(11.0).color(tp.text_secondary));
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(crate::ui_kit::mono_meta(val, 11.2, col));
                                });
                            });
                        }
                        ui.add_space(8.0);
                        if draw_chamfer_btn(ui, vec2(sat_w - 20.0, 26.0), "潜入 -480m 记忆星渊", true, false, tp).clicked() {
                            jump_memory = true;
                        }
                        },
                    );
                });
            self.ion_oneshot.echo_sat_pos = Some(pos);
            if jump_memory {
                self.ion_oneshot.set_depth(IonDepth::MemoryAbyss, false);
            }
        }

        if show_sats && self.ion_oneshot.gal_sat_visible {
            let default_pos = pos2(cr_rect.right() + 58.0, cr_rect.center().y + 160.0);
            let mut pos = self.ion_oneshot.gal_sat_pos.unwrap_or(default_pos);
            let sat_w = 248.0_f32;
            let sat_h = 132.0_f32;
            pos.x = pos.x.clamp(screen.left() + 88.0, (screen.right() - sat_w - 52.0).max(screen.left() + 88.0));
            pos.y = pos.y.clamp(screen.top() + 54.0, (screen.bottom() - sat_h - 30.0).max(screen.top() + 54.0));
            let mut pick_wp: Option<(usize, [f32; 2])> = None;
            let mut picker_failed = false;
            egui::Area::new(Id::new("ion_oneshot_gal_sat"))
                .order(Order::Foreground)
                .fixed_pos(pos)
                .show(ctx, |ui| {
                    let sr = Rect::from_min_size(pos, vec2(sat_w, sat_h));
                    draw_tactical_glass_card(ui.painter(), sr, tp, [10.0, 2.0, 10.0, 2.0], 170);
                    Frame::NONE.inner_margin(Margin::same(10)).show(ui, |ui| {
                        ui.set_width(sat_w - 20.0);
                        let hdr = ui
                            .horizontal(|ui| {
                                ui.label(
                                    crate::ui_kit::bold_text("胶片岛", 11.2, tp.text_primary),
                                );
                                ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                    if draw_chamfer_btn(ui, vec2(52.0, 22.0), "+ 导入", false, false, tp).clicked() {
                                        if !self.ion_oneshot.open_file_picker() {
                                            picker_failed = true;
                                        }
                                    }
                                });
                            })
                            .response;
                        let dr = ui.interact(hdr.rect, Id::new("ion_gal_sat_drag"), Sense::drag());
                        if dr.dragged() {
                            pos += dr.drag_delta();
                            pos.x = pos.x.clamp(screen.left() + 88.0, (screen.right() - sat_w - 52.0).max(screen.left() + 88.0));
                            pos.y = pos.y.clamp(screen.top() + 54.0, (screen.bottom() - sat_h - 30.0).max(screen.top() + 54.0));
                        }
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
                            for (idx, e) in ION_WALLPAPER_GALLERY.iter().enumerate() {
                                let act = active_ion_optics_config().active_pack
                                    == IonWallpaperPack::Ion8
                                    && active_ion_optics_config().wallpaper_index == idx;
                                let resp = draw_chamfer_btn(ui, vec2(52.0, 28.0), e.code, act, false, tp);
                                let center_pt = resp.rect.center();
                                if resp.on_hover_text(e.title_zh).clicked() {
                                    pick_wp = Some((idx, to_aspect(center_pt, screen)));
                                }
                            }
                        });
                    });
                });
            self.ion_oneshot.gal_sat_pos = Some(pos);
            if picker_failed {
                self.show_toast("当前平台暂不支持系统文件选择框，请直接拖图进窗口", false);
            }
            if let Some((idx, uv)) = pick_wp {
                self.ion_oneshot_select_pack_item(IonWallpaperPack::Ion8, idx, uv);
            }
        }
    }

    /// Depth 2 · `-480m 记忆`: Constellation Overview | ECHO Hub (8 subtabs) | Cognitive | DejaVu
    fn render_ion_oneshot_l2_memory(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        tp: &ThemePalette,
    ) {
        let shell = shell_bounds(screen);
        let mut next_mv: Option<IonMemoryView> = None;
        egui::Area::new(Id::new("ion_oneshot_l2_tabs"))
            .order(Order::Foreground)
            .fixed_pos(pos2(shell.left(), shell.top() - 2.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (mv, lbl, w) in [
                        (IonMemoryView::Constellation, "星渊总览", 98.0),
                        (IonMemoryView::EchoHub, "ECHO 记忆中枢", 112.0),
                        (IonMemoryView::Cognitive, "认知与情绪", 94.0),
                        (IonMemoryView::DejaVu, "既视感认识卡", 104.0),
                    ] {
                        if draw_chamfer_btn(
                            ui,
                            vec2(w, 26.0),
                            lbl,
                            self.ion_oneshot.memory_view == mv,
                            false,
                            tp,
                        )
                        .clicked()
                        {
                            next_mv = Some(mv);
                        }
                    }
                });
            });
        if let Some(mv) = next_mv {
            self.ion_oneshot.memory_view = mv;
            match mv {
                IonMemoryView::EchoHub => {
                    self.memory_view_tab = MemoryViewTab::Echo;
                    self.fetch_memory_view_subtab(MemoryViewTab::Echo);
                }
                IonMemoryView::Cognitive => {
                    self.memory_view_tab = MemoryViewTab::Cognitive;
                    self.fetch_memory_view_subtab(MemoryViewTab::Cognitive);
                }
                IonMemoryView::DejaVu => {
                    self.memory_view_tab = MemoryViewTab::DejaVu;
                    self.fetch_memory_view_subtab(MemoryViewTab::DejaVu);
                }
                IonMemoryView::Constellation => {}
            }
        }

        let body = Rect::from_min_max(pos2(shell.left(), shell.top() + 34.0), shell.max);
        match self.ion_oneshot.memory_view {
            IonMemoryView::Constellation => {
                // The node list, edges, selected evidence and access decisions
                // come from the same live topology as the ECHO workspace.
                let previous = self.panels.echo_sub_tab;
                self.panels.echo_sub_tab = EchoSubTab::StarMap;
                render_clamped_panel_shell(
                    ctx, "ion_oneshot_l2_map", body, "-480m", "ECHO 记忆星图", "LIVE GRAPH", tp,
                    |ui| {
                        crate::panels::render_echo_starmap_subtab(
                            ui, &self.api, &mut self.panels, self.elapsed,
                        );
                    },
                );
                if self.panels.echo_sub_tab == EchoSubTab::StarMap {
                    self.panels.echo_sub_tab = previous;
                } else {
                    // The graph's search action has already issued a query.
                    self.panels.echo_jouska_active = None;
                    self.ion_oneshot.memory_view = IonMemoryView::EchoHub;
                }
            }
            IonMemoryView::EchoHub => {
                render_clamped_panel_shell(
                    ctx,
                    "ion_oneshot_l2_echo",
                    body,
                    "-480m",
                    "ECHO 记忆中枢",
                    "GRAPH · FTS5 · LEDGER",
                    tp,
                    |ui| {
                        self.panels.refresh_memory_receipt();
                        render_echo_panel(ui, &self.api, &mut self.panels, self.elapsed);
                        sync_v452_cross_module_links(
                            &mut self.panels,
                            &mut self.chat.inspector,
                            &mut self.governance_panel,
                            &mut self.last_synced_ledger_view,
                        );
                    },
                );
            }
            IonMemoryView::Cognitive => {
                let mut pending_act = None;
                render_clamped_panel_shell(
                    ctx,
                    "ion_oneshot_l2_cog",
                    body,
                    "-480m",
                    "认知与情绪哨兵",
                    "COGNITIVE",
                    tp,
                    |ui| {
                        pending_act = render_cognitive_panel_with_actions(
                            ui,
                            &self.api,
                            &mut self.panels,
                            self.elapsed,
                        );
                    },
                );
                if let Some(act) = pending_act {
                    self.handle_always_on_intent_action(act);
                }
            }
            IonMemoryView::DejaVu => {
                render_clamped_panel_shell(
                    ctx,
                    "ion_oneshot_l2_dejavu",
                    body,
                    "-480m",
                    "既视感认识卡",
                    "DEJAVU",
                    tp,
                    |ui| {
                        render_dejavu_panel(ui, &self.api, &mut self.panels, self.elapsed);
                    },
                );
            }
        }
    }

    /// Depth 3 · `-800m 工坊`: Complete Tools domain (Automation / Collaboration / Extensions / Governance)
    fn render_ion_oneshot_l3_workshop(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        tp: &ThemePalette,
    ) {
        let shell = shell_bounds(screen);
        let mut next_sec: Option<ToolsSubSection> = None;
        egui::Area::new(Id::new("ion_oneshot_l3_tabs"))
            .order(Order::Foreground)
            .fixed_pos(pos2(shell.left(), shell.top() - 2.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for sec in ToolsSubSection::ALL {
                        if draw_chamfer_btn(
                            ui,
                            vec2(140.0, 26.0),
                            short_workshop_label(sec),
                            self.ion_oneshot.workshop_sec == sec,
                            false,
                            tp,
                        )
                        .clicked()
                        {
                            next_sec = Some(sec);
                        }
                    }
                });
            });
        if let Some(sec) = next_sec {
            self.ion_oneshot.workshop_sec = sec;
            self.select_tools_sub_section(sec);
        }

        let body = Rect::from_min_max(pos2(shell.left(), shell.top() + 34.0), shell.max);
        let active_sec = self.ion_oneshot.workshop_sec;
        let ws_title = short_workshop_label(active_sec);
        render_clamped_panel_shell(
            ctx,
            "ion_oneshot_l3_body",
            body,
            "-800m",
            ws_title,
            "WORKSHOP · TOOLS",
            tp,
            |ui| {
                self.render_tools_sub_section_body(ctx, ui, active_sec);
            },
        );
    }

    /// Depth 4 · `-1200m 核芯`: ION Optics & Gallery + All 7 Real Settings Sub-Tabs Inline
    fn render_ion_oneshot_l4_core(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        tp: &ThemePalette,
    ) {
        let shell = shell_bounds(screen);
        let mut next_cv: Option<IonCoreView> = None;
        egui::Area::new(Id::new("ion_oneshot_l4_tabs"))
            .order(Order::Foreground)
            .fixed_pos(pos2(shell.left(), shell.top() - 2.0))
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 5.0;
                    if draw_chamfer_btn(
                        ui,
                        vec2(114.0, 26.0),
                        "ION 光学与壁纸",
                        self.ion_oneshot.core_view == IonCoreView::OpticsAndGallery,
                        self.ion_oneshot.core_view == IonCoreView::OpticsAndGallery,
                        tp,
                    )
                    .clicked()
                    {
                        next_cv = Some(IonCoreView::OpticsAndGallery);
                    }
                    for sub in SettingsSubTab::ALL {
                        let act = self.ion_oneshot.core_view == IonCoreView::Settings(sub);
                        if draw_chamfer_btn(ui, vec2(74.0, 26.0), short_settings_label(sub), act, false, tp).clicked() {
                            next_cv = Some(IonCoreView::Settings(sub));
                        }
                    }
                });
            });
        if let Some(cv) = next_cv {
            self.ion_oneshot.core_view = cv;
            if let IonCoreView::Settings(sub) = cv {
                settings_panel::select_settings_subtab(&self.api, &mut self.settings, sub);
            }
        }

        let body = Rect::from_min_max(pos2(shell.left(), shell.top() + 34.0), shell.max);
        match self.ion_oneshot.core_view {
            IonCoreView::OpticsAndGallery => self.render_ion_oneshot_optics_and_gallery(ctx, screen, body, tp),
            IonCoreView::Settings(sub) => {
                if self.settings.sub_tab != sub {
                    self.settings.sub_tab = sub;
                }
                if sub == SettingsSubTab::ThemeCenter && !self.theme_center.remote_themes_loaded {
                    self.theme_center.remote_themes_loaded = true;
                    self.api.fetch_themes();
                }
                if sub == SettingsSubTab::ThemeCenter
                    && self.theme_center.active_tab == ThemeCenterTab::OnlineStore
                    && !self.theme_center.store_loaded
                    && !self.theme_center.store_busy
                {
                    self.theme_center.store_busy = true;
                    self.api.fetch_theme_store(false);
                }
                self.theme_center.low_power_lite_mode = self.low_power_lite_mode;
                let mut tc_act = None;
                let mut du_acts = Vec::new();
                render_clamped_panel_shell(
                    ctx,
                    "ion_oneshot_l4_settings",
                    body,
                    "-1200m",
                    short_settings_label(sub),
                    "SETTINGS",
                    tp,
                    |ui| {
                        let (a, d) = render_settings_panel_with_addons(
                            ui,
                            &self.api,
                            &mut self.settings,
                            self.harnesses.as_ref(),
                            &mut self.theme_center,
                            Some(ThemeCenterAssets {
                                v22_assets: &self.v22_assets,
                                tex_cache: &mut self.v22_tex_cache,
                                live2d_bank: &self.live2d_bank,
                                p3r_catalog: Some(&self.p3r_wallpapers),
                                tide_r2_assets: &mut self.tide_r2.assets,
                            }),
                            Some(&mut self.dual_updater),
                            self.elapsed,
                        );
                        tc_act = a;
                        du_acts = d;
                    },
                );
                if !du_acts.is_empty() {
                    self.apply_dual_updater_actions(du_acts);
                }
                if let Some(a) = tc_act {
                    self.handle_theme_center_action(ctx, a);
                }
            }
        }
    }

    fn render_ion_oneshot_optics_and_gallery(
        &mut self,
        ctx: &egui::Context,
        screen: Rect,
        body: Rect,
        tp: &ThemePalette,
    ) {
        let gap = 16.0_f32;
        let pod_w = (body.width() * 0.34).clamp(280.0, 412.0);
        let gal_w = (body.width() - pod_w - gap).max(240.0);
        let h = body.height().max(380.0);

        let mut cfg = active_ion_optics_config();
        let mut changed = false;
        let mut open_classic = false;
        let mut toggle_theme = false;

        let pod_rect = Rect::from_min_size(body.min, vec2(pod_w, h));
        let pod_inner = Rect::from_min_max(
            pos2(pod_rect.left() + 14.0, pod_rect.top() + 38.0),
            pos2(pod_rect.right() - 14.0, pod_rect.bottom() - 14.0),
        );
        egui::Area::new(Id::new("ion_oneshot_l4_core_pod"))
            .order(Order::Middle)
            .fixed_pos(pod_rect.min)
            .show(ctx, |ui| {
                let _ = ui.allocate_exact_size(pod_rect.size(), Sense::hover());
                draw_tactical_glass_card(ui.painter(), pod_rect, tp, [14.0, 3.0, 14.0, 3.0], 180);
                draw_hazard_header_strip(ui.painter(), pod_rect, "-1200m", "光学协议核芯", cfg.mode.badge_en(), tp);
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(pod_inner).layout(egui::Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_clip_rect(pod_inner);
                        let iw = pod_inner.width();
                        let bw3 = ((iw - 12.0) / 3.0).max(70.0);
                        let bw_bfly = (iw - bw3 - 6.0).max(140.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            for m in [IonOpticsMode::Orbit, IonOpticsMode::Singularity, IonOpticsMode::Fission] {
                                if draw_chamfer_btn(ui, vec2(bw3, 28.0), m.label_zh(), cfg.mode == m, false, tp).clicked() {
                                    cfg.mode = m;
                                    changed = true;
                                    ion::request_ion_singularity_burst();
                                }
                            }
                        });
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if draw_chamfer_btn(ui, vec2(bw3, 28.0), IonOpticsMode::Overdrive.label_zh(), cfg.mode == IonOpticsMode::Overdrive, false, tp).clicked() {
                                cfg.mode = IonOpticsMode::Overdrive;
                                changed = true;
                                ion::request_ion_singularity_burst();
                            }
                            if draw_chamfer_gradient_btn(ui, vec2(bw_bfly, 28.0), "星蝶共鸣 · BUTTERFLY", cfg.mode == IonOpticsMode::Butterfly, tp).clicked() {
                                cfg.mode = IonOpticsMode::Butterfly;
                                changed = true;
                                ion::request_ion_singularity_burst();
                            }
                        });

                        ui.add_space(30.0);
                        let col_gap = 14.0_f32;
                        let sl_w = ((iw - col_gap) * 0.5).max(100.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = col_gap;
                            changed |= draw_ion_tactical_slider(ui, "ion_sl_ior", sl_w, "折射率 IOR", format!("{:.2}", cfg.ior), &mut cfg.ior, 1.10..=1.85, tp);
                            changed |= draw_ion_tactical_slider(ui, "ion_sl_disp", sl_w, "色散 Cauchy", format!("{:.3}", cfg.dispersion), &mut cfg.dispersion, 0.0..=0.16, tp);
                        });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = col_gap;
                            changed |= draw_ion_tactical_slider(ui, "ion_sl_caus", sl_w, "焦散 Caustic", format!("{:.2}×", cfg.caustic), &mut cfg.caustic, 0.0..=2.0, tp);
                            changed |= draw_ion_tactical_slider(ui, "ion_sl_visc", sl_w, "黏度 smin", format!("{:.3}", cfg.viscosity), &mut cfg.viscosity, 0.02..=0.18, tp);
                        });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = col_gap;
                            changed |= draw_ion_tactical_slider(ui, "ion_sl_star", sl_w, "星河强度", format!("{:.2}×", cfg.star_flow_gain), &mut cfg.star_flow_gain, 0.30..=2.0, tp);
                            changed |= draw_ion_tactical_slider(ui, "ion_sl_warp", sl_w, "切边折射", format!("{:.0} px", cfg.panel_warp_px), &mut cfg.panel_warp_px, 0.0..=60.0, tp);
                        });

                        ui.add_space(32.0);
                        let act_w = ((iw - 12.0) * 0.44).max(90.0);
                        let act_s = ((iw - act_w - 12.0) * 0.56).max(76.0);
                        let act_l = (iw - act_w - act_s - 12.0).max(66.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if draw_chamfer_btn(ui, vec2(act_w, 34.0), "奇点潮涌", true, false, tp).clicked() {
                                ion::request_ion_singularity_burst();
                                ion::emit_ion_ui_fission_burst([0.32, 0.50], 1.5);
                            }
                            if draw_chamfer_btn(ui, vec2(act_s, 34.0), "0.35× 慢镜", cfg.slow_mo, false, tp).clicked() {
                                cfg.slow_mo = !cfg.slow_mo;
                                changed = true;
                            }
                            if draw_chamfer_btn(ui, vec2(act_l, 34.0), if tp.is_light { "曜石暗场" } else { "白昼协议" }, false, false, tp).clicked() {
                                toggle_theme = true;
                            }
                        });
                        ui.add_space(12.0);
                        if draw_chamfer_btn(ui, vec2(iw, 28.0), "切换经典工作台", false, false, tp).clicked() {
                            open_classic = true;
                        }
                        ui.with_layout(egui::Layout::bottom_up(Align::Center), |ui| {
                            ui.label(
                                egui::RichText::new("向上滚动，浮回 0m 净海")
                                    .size(11.0)
                                    .color(tp.text_secondary),
                            );
                        });
                    },
                );
            });
        if changed {
            set_active_ion_optics_config(cfg);
        }
        if toggle_theme {
            cfg.light_mode = !cfg.light_mode;
            set_active_ion_optics_config(cfg);
        }
        if open_classic {
            if self.set_desktop_ui_preset("classic") {
                self.show_toast("已切换到经典工作台，按 F8 返回星潮", true);
            }
        }

        // Right Extensible Gallery Pod (tall 4×2 cinema posters matching concept v62_05)
        let gal_rect = Rect::from_min_size(pos2(pod_rect.right() + gap, body.top()), vec2(gal_w, h));
        let gal_inner = Rect::from_min_max(
            pos2(gal_rect.left() + 14.0, gal_rect.top() + 36.0),
            pos2(gal_rect.right() - 14.0, gal_rect.bottom() - 14.0),
        );
        let mut pick_item: Option<(IonWallpaperPack, usize, [f32; 2])> = None;
        let mut switch_pack: Option<IonWallpaperPack> = None;
        let mut picker_failed = false;
        let p3r_cnt = self.p3r_wallpapers.entries().len();
        let cus_cnt = self.ion_oneshot.custom_wallpapers.len();
        egui::Area::new(Id::new("ion_oneshot_l4_gallery"))
            .order(Order::Middle)
            .fixed_pos(gal_rect.min)
            .show(ctx, |ui| {
                let _ = ui.allocate_exact_size(gal_rect.size(), Sense::hover());
                draw_tactical_glass_card(ui.painter(), gal_rect, tp, [14.0, 3.0, 14.0, 3.0], 175);
                draw_hazard_header_strip(ui.painter(), gal_rect, "", "星潮连换画廊 · 双纹理棱镜水波切图", "EXTENSIBLE", tp);
                ui.allocate_new_ui(
                    egui::UiBuilder::new().max_rect(gal_inner).layout(egui::Layout::top_down(Align::Min)),
                    |ui| {
                        ui.set_clip_rect(gal_inner);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            if draw_chamfer_btn(ui, vec2(96.0, 24.0), "星潮 01–08", cfg.active_pack == IonWallpaperPack::Ion8, false, tp).clicked() {
                                switch_pack = Some(IonWallpaperPack::Ion8);
                            }
                            if draw_chamfer_btn(ui, vec2(92.0, 24.0), &format!("P3R ({p3r_cnt})"), cfg.active_pack == IonWallpaperPack::P3r, false, tp).clicked() {
                                switch_pack = Some(IonWallpaperPack::P3r);
                            }
                            if draw_chamfer_btn(ui, vec2(98.0, 24.0), &format!("自定义 ({cus_cnt})"), cfg.active_pack == IonWallpaperPack::Custom, false, tp).clicked() {
                                switch_pack = Some(IonWallpaperPack::Custom);
                            }
                            ui.with_layout(egui::Layout::right_to_left(Align::Center), |ui| {
                                if draw_chamfer_btn(ui, vec2(120.0, 24.0), "+ 导入 P3R / 壁纸", false, false, tp).clicked() {
                                    if !self.ion_oneshot.open_file_picker() {
                                        picker_failed = true;
                                    }
                                }
                            });
                        });
                        ui.add_space(10.0);
                        let cols = 4usize;
                        let card_gap = 10.0_f32;
                        let grid_w = gal_inner.width();
                        let grid_h = (gal_inner.height() - 36.0).max(200.0);
                        let card_w = ((grid_w - card_gap * (cols - 1) as f32) / cols as f32).max(100.0);
                        let card_h = ((grid_h - card_gap) * 0.5).clamp(138.0, 360.0);

                        let paint_poster_card = |ui: &mut Ui, cr: Rect, code: &str, title: &str, sub: &str, tex: Option<(TextureId, [usize; 2])>, act: bool| -> egui::Response {
                            let resp = ui.interact(cr, ui.next_auto_id(), Sense::click());
                            if resp.hovered() {
                                ctx.set_cursor_icon(CursorIcon::PointingHand);
                            }
                            if let Some((tid, sz)) = tex {
                                let uv = compute_cover_uv(cr, sz, 0.52, 0.22);
                                ui.painter().image(tid, cr, uv, Color32::WHITE);
                            } else {
                                ui.painter().rect_filled(cr, CornerRadius::same(2), tp.bg_input);
                            }
                            let ov_h = 44.0_f32.min(cr.height() * 0.34);
                            let ov = Rect::from_min_max(pos2(cr.left(), cr.bottom() - ov_h), cr.right_bottom());
                            let op = ui.painter().with_clip_rect(ov);
                            op.rect_filled(ov, CornerRadius::ZERO, Color32::from_rgba_unmultiplied(4, 10, 22, 204));
                            op.text(pos2(ov.left() + 8.0, ov.top() + 14.0), Align2::LEFT_CENTER, title, FontId::proportional(11.6), Color32::WHITE);
                            if !sub.is_empty() {
                                op.text(pos2(ov.left() + 8.0, ov.top() + 30.0), Align2::LEFT_CENTER, sub, FontId::proportional(11.0), Color32::from_rgba_unmultiplied(0xC8, 0xDF, 0xF5, 215));
                            }
                            let cg = ui.painter().layout_no_wrap(code.to_string(), FontId::monospace(11.0), if act { ION_TACTICAL_INK } else { Color32::WHITE });
                            let badge = Rect::from_min_size(pos2(cr.left() + 6.0, cr.top() + 6.0), vec2(cg.size().x + 10.0, 18.0));
                            ui.painter().rect_filled(badge, CornerRadius::same(2), if act { ION_TACTICAL_YELLOW } else { Color32::from_rgba_unmultiplied(6, 16, 32, 212) });
                            ui.painter().galley(pos2(badge.left() + 5.0, badge.center().y - cg.size().y * 0.5), cg, if act { ION_TACTICAL_INK } else { Color32::WHITE });
                            let stroke_col = if act { ION_TACTICAL_YELLOW } else if resp.hovered() { tp.accent_primary } else { palette::with_alpha(tp.hairline, 160) };
                            ui.painter().rect_stroke(cr, CornerRadius::same(2), Stroke::new(if act { 2.0_f32 } else { 1.0_f32 }, stroke_col), StrokeKind::Inside);
                            resp
                        };

                        ScrollArea::vertical()
                            .id_salt("ion_oneshot_gal_grid")
                            .max_height(grid_h)
                            .show(ui, |ui| {
                                match cfg.active_pack {
                                    IonWallpaperPack::Ion8 => {
                                        egui::Grid::new("ion_os_g8").spacing(vec2(card_gap, card_gap)).show(ui, |ui| {
                                            for (i, e) in ION_WALLPAPER_GALLERY.iter().enumerate() {
                                                let (cr, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
                                                let tex = if ui.is_rect_visible(cr) {
                                                    self.v22_tex_cache.load_ion_thumbnail(ctx, &self.v22_assets, i)
                                                } else { None };
                                                let resp = paint_poster_card(ui, cr, e.code, e.title_zh, e.mood_zh, tex, cfg.wallpaper_index == i);
                                                if resp.clicked() {
                                                    pick_item = Some((IonWallpaperPack::Ion8, i, to_aspect(cr.center(), screen)));
                                                }
                                                if (i + 1) % cols == 0 {
                                                    ui.end_row();
                                                }
                                            }
                                        });
                                    }
                                    IonWallpaperPack::P3r => {
                                        let p3r_entries = self.p3r_wallpapers.entries();
                                        if p3r_entries.is_empty() {
                                            ui.label(egui::RichText::new("暂未发现本地 P3R 壁纸包，可点右上角「+ 导入 P3R / 壁纸」或直接拖图进窗口。").size(12.0).color(tp.text_secondary));
                                        } else {
                                            egui::Grid::new("ion_os_gp3r").spacing(vec2(card_gap, card_gap)).show(ui, |ui| {
                                                for (i, e) in p3r_entries.iter().enumerate() {
                                                    let code = format!("{:02}", i + 1);
                                                    let (cr, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
                                                    let tex = if ui.is_rect_visible(cr) {
                                                        self.v22_tex_cache.load_p3r_wallpaper_thumbnail(ctx, e, 384)
                                                    } else { None };
                                                    let resp = paint_poster_card(ui, cr, &code, e.character_name_zh, "P3R 画廊", tex, self.ion_oneshot.active_p3r_idx == i);
                                                    if resp.clicked() {
                                                        pick_item = Some((IonWallpaperPack::P3r, i, to_aspect(cr.center(), screen)));
                                                    }
                                                    if (i + 1) % cols == 0 {
                                                        ui.end_row();
                                                    }
                                                }
                                            });
                                        }
                                    }
                                    IonWallpaperPack::Custom => {
                                        if self.ion_oneshot.custom_wallpapers.is_empty() {
                                            ui.label(egui::RichText::new("把任意 PNG / JPG / WebP 壁纸直接拖进窗口，或点击右上角「+ 导入 P3R / 壁纸」。").size(12.0).color(tp.text_secondary));
                                        } else {
                                            egui::Grid::new("ion_os_gcus").spacing(vec2(card_gap, card_gap)).show(ui, |ui| {
                                                for (i, e) in self.ion_oneshot.custom_wallpapers.iter().enumerate() {
                                                    let (cr, _) = ui.allocate_exact_size(vec2(card_w, card_h), Sense::hover());
                                                    let tex = if ui.is_rect_visible(cr) {
                                                        self.v22_tex_cache.load_local_thumbnail(ctx, Path::new(&e.path))
                                                    } else { None };
                                                    let resp = paint_poster_card(ui, cr, &e.code, &e.title, "本地导入", tex, self.ion_oneshot.active_custom_idx == i);
                                                    if resp.clicked() {
                                                        pick_item = Some((IonWallpaperPack::Custom, i, to_aspect(cr.center(), screen)));
                                                    }
                                                    if (i + 1) % cols == 0 {
                                                        ui.end_row();
                                                    }
                                                }
                                            });
                                        }
                                    }
                                }
                            });
                    },
                );
            });

        if picker_failed {
            self.show_toast("当前平台暂不支持系统文件选择框，请直接拖图进窗口", false);
        }
        if let Some(pack) = switch_pack {
            let idx = match pack {
                IonWallpaperPack::Ion8 => cfg.wallpaper_index,
                IonWallpaperPack::P3r => self.ion_oneshot.active_p3r_idx,
                IonWallpaperPack::Custom => self.ion_oneshot.active_custom_idx,
            };
            self.ion_oneshot_select_pack_item(pack, idx, [0.25, 0.0]);
        } else if let Some((pack, idx, uv)) = pick_item {
            self.ion_oneshot_select_pack_item(pack, idx, uv);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn oneshot_springs_settle_and_preserve_velocity_on_interrupt() {
        let mut os = IonOneShotState::default();
        assert_eq!(os.depth, IonDepth::Surface);
        assert_eq!(os.depth.dim_bg(), 0.0);
        os.set_depth(IonDepth::Dialogue, false);
        for _ in 0..10 {
            os.step_physics(1.0 / 60.0, false);
        }
        let v_mid = os.layer_springs[1].1;
        assert!(v_mid.abs() > 0.05, "spring should carry non-zero velocity mid-flight");
        // Interrupt mid-flight to Workshop
        os.set_depth(IonDepth::Workshop, false);
        assert!(
            (os.layer_springs[1].1 - v_mid).abs() < 0.001,
            "mid-flight interruption must preserve exact velocity"
        );
        assert!(os.dive_rings.iter().filter(|r| r.active).count() >= 2);
        // Settle
        for _ in 0..180 {
            os.step_physics(1.0 / 60.0, false);
        }
        assert!((os.layer_springs[3].0).abs() < 0.02);
        assert!((os.depth_z - 3.0).abs() < 0.08);
    }

    #[test]
    fn oneshot_slow_mo_scales_time_step() {
        let mut fast = IonOneShotState::default();
        let mut slow = IonOneShotState::default();
        fast.set_depth(IonDepth::Dialogue, false);
        slow.set_depth(IonDepth::Dialogue, false);
        for _ in 0..8 {
            fast.step_physics(1.0 / 60.0, false);
            slow.step_physics(1.0 / 60.0, true);
        }
        assert!(slow.dive_rings[0].rad < fast.dive_rings[0].rad);
        assert!(slow.shader_time < fast.shader_time);
    }

    #[test]
    fn oneshot_zero_dimming_all_depths() {
        for d in IonDepth::ALL {
            assert_eq!(d.dim_bg(), 0.0);
        }
    }
}
