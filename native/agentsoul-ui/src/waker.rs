//! UI wakeup boundary decoupling background services from the rendering toolkit.
//!
//! Replaces direct `egui::Context::request_repaint()` calls so background threads
//! never force hidden windows into a `ControlFlow::Poll` spin loop.

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;

/// Toolkit-agnostic wakeup contract implemented by the host window loop.
pub trait UiWaker: Send + Sync {
    /// Request one redraw if and only if the target window is visible.
    fn wake(&self);

    /// Report whether the target surface is currently visible to the user.
    fn is_visible(&self) -> bool {
        true
    }

    /// Wake only when visible; returns `true` if a wake signal was emitted.
    fn wake_if_visible(&self) -> bool {
        if self.is_visible() {
            self.wake();
            true
        } else {
            false
        }
    }
}

/// Inert waker for headless tests and CLI checks.
#[derive(Debug, Default, Clone, Copy)]
pub struct NoopUiWaker;

impl UiWaker for NoopUiWaker {
    fn wake(&self) {}
}

/// Lock-free visibility-aware waker suitable for async workers & unit tests.
#[derive(Debug, Clone)]
pub struct AtomicUiWaker {
    visible: Arc<AtomicBool>,
    dirty: Arc<AtomicBool>,
    wake_count: Arc<AtomicU64>,
}

impl Default for AtomicUiWaker {
    fn default() -> Self {
        Self::new(true)
    }
}

impl AtomicUiWaker {
    pub fn new(initially_visible: bool) -> Self {
        Self {
            visible: Arc::new(AtomicBool::new(initially_visible)),
            dirty: Arc::new(AtomicBool::new(false)),
            wake_count: Arc::new(AtomicU64::new(0)),
        }
    }

    pub fn set_visible(&self, visible: bool) {
        self.visible.store(visible, Ordering::Release);
    }

    pub fn take_dirty(&self) -> bool {
        self.dirty.swap(false, Ordering::AcqRel)
    }

    pub fn wake_count(&self) -> u64 {
        self.wake_count.load(Ordering::Acquire)
    }
}

impl UiWaker for AtomicUiWaker {
    fn wake(&self) {
        self.dirty.store(true, Ordering::Release);
        self.wake_count.fetch_add(1, Ordering::Relaxed);
    }

    fn is_visible(&self) -> bool {
        self.visible.load(Ordering::Acquire)
    }
}
