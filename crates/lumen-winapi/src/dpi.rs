//! Per-monitor DPI — `plan.md` Phase 1, "multi-monitor and per-monitor DPI are
//! first-class from day one".
//!
//! This must be the **first thing** the process does. A process that is not per-monitor
//! DPI aware gets lied to by Windows: window rectangles, monitor bounds and cursor
//! positions are all silently scaled, and a dock positioned from those numbers lands in
//! the wrong place on any display that is not at 100%. Nothing downstream can fix that.

use windows_sys::Win32::UI::HiDpi::{
    GetDpiForWindow, SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};

/// DPI at 100% scaling. Windows reports scaling as a DPI relative to this.
pub const BASE_DPI: u32 = 96;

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
pub fn scale_for(host: &crate::tray::HostWindow) -> f32 {
    // SAFETY: the HWND comes from a live `HostWindow` we own.
    let dpi = unsafe { GetDpiForWindow(host.hwnd()) };
    if dpi == 0 {
        return 1.0;
    }
    dpi as f32 / BASE_DPI as f32
}

/// Convert logical pixels to physical pixels for a given scale.
pub fn to_physical(logical: i32, scale: f32) -> i32 {
    (logical as f32 * scale).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scales_logical_sizes_the_way_windows_does() {
        assert_eq!(to_physical(48, 1.0), 48);
        assert_eq!(to_physical(48, 1.5), 72);
        assert_eq!(to_physical(48, 1.25), 60);
        // 1.75 on a 47px size rounds up, matching Windows' own rounding.
        assert_eq!(to_physical(47, 1.75), 82);
    }
}
