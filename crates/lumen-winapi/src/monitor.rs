//! Monitors: bounds, work area and DPI.

use anyhow::{bail, Result};
use lumen_core::geometry::Rect;
use windows_sys::Win32::Foundation::{LPARAM, POINT, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    EnumDisplayMonitors, GetMonitorInfoW, MonitorFromPoint, HDC, HMONITOR, MONITORINFO,
    MONITOR_DEFAULTTOPRIMARY,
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
    /// Whether this is the primary monitor.
    pub primary: bool,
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
            primary: true,
        })
    }
}

/// `MONITORINFOF_PRIMARY`.
const PRIMARY_FLAG: u32 = 1;

fn describe(handle: HMONITOR) -> Option<Monitor> {
    // SAFETY: `info` is zeroed with its size set as the API requires; a stale handle fails.
    unsafe {
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(handle, &mut info) == 0 {
            return None;
        }
        let (mut dpi_x, mut dpi_y) = (0u32, 0u32);
        if GetDpiForMonitor(handle, MDT_EFFECTIVE_DPI, &mut dpi_x, &mut dpi_y) != 0 {
            dpi_x = lumen_core::geometry::BASE_DPI;
        }
        Some(Monitor {
            rect: from_win(info.rcMonitor),
            work: from_win(info.rcWork),
            dpi: dpi_x,
            primary: info.dwFlags & PRIMARY_FLAG != 0,
        })
    }
}

unsafe extern "system" fn collect(
    handle: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    data: LPARAM,
) -> i32 {
    let found = &mut *(data as *mut Vec<Monitor>);
    if let Some(monitor) = describe(handle) {
        found.push(monitor);
    }
    1
}

/// Every connected monitor.
pub fn all() -> Vec<Monitor> {
    let mut found: Vec<Monitor> = Vec::new();
    // SAFETY: the callback only pushes into `found`, which outlives the enumeration.
    unsafe {
        EnumDisplayMonitors(
            std::ptr::null_mut(),
            std::ptr::null(),
            Some(collect),
            &mut found as *mut Vec<Monitor> as LPARAM,
        );
    }
    found
}

/// The monitor the dock belongs on, per `lumen_core::dock::pick_monitor`.
pub fn choose(follow_focus: bool) -> Result<Monitor> {
    let monitors = all();
    let spots: Vec<lumen_core::dock::MonitorSpot> = monitors
        .iter()
        .map(|m| lumen_core::dock::MonitorSpot {
            rect: m.rect,
            primary: m.primary,
        })
        .collect();
    let focus = if follow_focus {
        crate::window_list::foreground().and_then(crate::window_list::center)
    } else {
        None
    };
    match lumen_core::dock::pick_monitor(&spots, follow_focus, focus) {
        Some(i) => Ok(monitors[i]),
        None => primary(),
    }
}
