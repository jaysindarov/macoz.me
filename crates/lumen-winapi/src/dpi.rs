//! Per-monitor DPI — `plan.md` Phase 1, "multi-monitor and per-monitor DPI are
//! first-class from day one".
//!
//! This must be the **first thing** the process does. A process that is not per-monitor
//! DPI aware gets lied to by Windows: window rectangles, monitor bounds and cursor
//! positions are all silently scaled, and a dock positioned from those numbers lands in
//! the wrong place on any display that is not at 100%. Nothing downstream can fix that.

use lumen_core::geometry::scale_from_dpi;
use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

/// Declare the process per-monitor DPI aware (v2). Call once, before any window exists.
///
/// Returns `false` if awareness was already set — by a manifest, or by an earlier call —
/// which is not an error.
pub fn enable_per_monitor_awareness() -> bool {
    // SAFETY: no pointers; the context value is a documented constant.
    unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) != 0 }
}

/// Scale factor for the monitor a window is currently on: 1.0 at 100%, 1.5 at 150%.
///
/// Every size that comes from config or design tokens is in logical pixels and must go
/// through this before it reaches Windows.
pub fn scale_for(window: &impl crate::handle::OwnedWindow) -> f32 {
    // SAFETY: the HWND comes from a live window this process owns (`OwnedWindow`).
    let dpi = unsafe { GetDpiForWindow(window.raw_hwnd().0) };
    scale_from_dpi(dpi)
}
