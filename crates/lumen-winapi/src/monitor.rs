//! Monitors: bounds, work area and DPI.

use anyhow::{bail, Result};
use lumen_core::geometry::Rect;
use windows_sys::Win32::Foundation::{POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromPoint, MONITORINFO, MONITOR_DEFAULTTOPRIMARY,
};
use windows_sys::Win32::UI::HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI};

/// One display, in physical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Monitor {
    /// Full bounds.
    pub rect: Rect,
    /// Bounds minus the taskbar and every registered appbar, ours included.
    pub work: Rect,
    /// Effective DPI (96 = 100%).
    pub dpi: u32,
}

impl Monitor {
    pub fn scale(&self) -> f32 {
        lumen_core::geometry::scale_from_dpi(self.dpi)
    }
}

fn from_win(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// The primary monitor. The dock lives there in v1; per-monitor placement comes later.
pub fn primary() -> Result<Monitor> {
    // SAFETY: plain value calls; `info` is zeroed with its size set as the API requires.
    unsafe {
        let handle = MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(handle, &mut info) == 0 {
            bail!("GetMonitorInfoW failed for the primary monitor");
        }
        let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
        if GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) != 0 {
            dpi_x = lumen_core::geometry::BASE_DPI;
        }
        Ok(Monitor {
            rect: from_win(info.rcMonitor),
            work: from_win(info.rcWork),
            dpi: dpi_x,
        })
    }
}
