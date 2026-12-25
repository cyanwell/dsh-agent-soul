//! `agentsoul-ui`: pure-Rust, zero-WebView GPUI Design System & Harness
//! component library for AgentSoul.
//!
//! Architecture boundaries:
//! - Depends only on `agentsoul-assets` and `gpui-kit` (`gpui` + `gpui-component`).
//! - Zero WebView / zero browser subprocess / zero `egui`/`eframe` coupling.
//! - Background threads notify the UI solely via [`UiWaker`].

pub mod components;
pub mod inspector;
pub mod optical;
pub mod tokens;
pub mod waker;

pub use components::{
    DiffHunk, DiffHunkDecision, DiffLine, DiffLineKind, DiffReviewCard, FloatingIslandTopBar,
    FoldingBadge, HarnessPrimitive, IonComposer, PauseTakeoverBar, PermissionDecision,
    PermissionGateCard, PermissionRisk, TakeoverState, ThinkingCapsule, ToolCallEntry,
    ToolGroupCard, WatermarkLevel, WatermarkPill,
};
pub use inspector::{AsyncPreviewMode, DevInspectorState};
pub use optical::OpticalSpec;
pub use tokens::{
    snap_to_grid_4px, wcag_contrast_ratio, AsyncState, DashedBaselineSpec, Density,
    FocusRingStyle, InteractionState, MotionBeat, MotionClock, MotionMode, StateStyle, UiTheme,
};
pub use waker::{AtomicUiWaker, NoopUiWaker, UiWaker};
