//! Linear-style built-in Dev Visual Inspector state (`component-gallery`).

use crate::tokens::{Density, MotionMode};
use agentsoul_assets::{ColorMode, ThemeArchetype};

/// Selectable async state for inspecting Rule 9 honesty in Component Gallery.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum AsyncPreviewMode {
    Unloaded,
    Empty,
    TrueZero,
    Disconnected,
    Cached,
    Ready,
}

impl AsyncPreviewMode {
    pub const ALL: [AsyncPreviewMode; 6] = [
        AsyncPreviewMode::Unloaded,
        AsyncPreviewMode::Empty,
        AsyncPreviewMode::TrueZero,
        AsyncPreviewMode::Disconnected,
        AsyncPreviewMode::Cached,
        AsyncPreviewMode::Ready,
    ];

    pub const fn label(self) -> &'static str {
        match self {
            AsyncPreviewMode::Unloaded => "未加载",
            AsyncPreviewMode::Empty => "空",
            AsyncPreviewMode::TrueZero => "真零",
            AsyncPreviewMode::Disconnected => "断连",
            AsyncPreviewMode::Cached => "缓存",
            AsyncPreviewMode::Ready => "实时",
        }
    }

    pub const fn requires_dashed_baseline(self) -> bool {
        matches!(
            self,
            AsyncPreviewMode::Unloaded
                | AsyncPreviewMode::Empty
                | AsyncPreviewMode::TrueZero
                | AsyncPreviewMode::Disconnected
        )
    }
}

/// Live controls for the Component Gallery's built-in Dev Visual Inspector.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DevInspectorState {
    pub archetype: ThemeArchetype,
    pub mode: ColorMode,
    pub density: Density,
    /// `G-050 / G-052`: strip glass, gradients, shadows & decorative accents to inspect pure structure.
    pub de_decorated: bool,
    /// Overlay the strict 4px baseline grid ruler across the gallery canvas.
    pub show_grid_overlay: bool,
    pub motion_mode: MotionMode,
    pub async_preview: AsyncPreviewMode,
}

impl Default for DevInspectorState {
    fn default() -> Self {
        Self {
            archetype: ThemeArchetype::IonFrameless,
            mode: ColorMode::Dark,
            density: Density::Comfortable,
            de_decorated: false,
            show_grid_overlay: false,
            motion_mode: MotionMode::Full,
            async_preview: AsyncPreviewMode::Ready,
        }
    }
}

impl DevInspectorState {
    pub fn toggle_mode(&mut self) {
        self.mode = match self.mode {
            ColorMode::Dark => ColorMode::Light,
            ColorMode::Light => ColorMode::Dark,
        };
    }

    pub fn toggle_de_decorated(&mut self) {
        self.de_decorated = !self.de_decorated;
    }

    pub fn toggle_grid_overlay(&mut self) {
        self.show_grid_overlay = !self.show_grid_overlay;
    }
}
