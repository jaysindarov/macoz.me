//! Appbar registration — `plan.md` Phase 1, `knowledge.md` §6.
//!
//! An appbar is a window that reserves space along a screen edge. Without this, a
//! maximized window covers the dock: Windows has no idea our dock exists and happily
//! sizes apps over the top of it. `SHAppBarMessage` is how the real taskbar does it, and
//! it is how we do it.
//!
//! The dance is `ABM_NEW` → `ABM_QUERYPOS` (Windows adjusts our rectangle around any
//! other appbars) → `ABM_SETPOS` (we commit), and `ABM_REMOVE` when we go away. Skipping
//! `ABM_REMOVE` leaves a dead reservation and a permanently shrunken desktop, so it runs
//! from `Drop`.

use anyhow::{bail, Result};
use tracing::debug;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MonitorFromWindow, MONITORINFO, MONITOR_DEFAULTTONEAREST,
};
use windows_sys::Win32::UI::Shell::{
    SHAppBarMessage, ABE_BOTTOM, ABE_LEFT, ABE_RIGHT, ABE_TOP, ABM_NEW, ABM_QUERYPOS, ABM_REMOVE,
    ABM_SETPOS, APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

use lumen_core::geometry::{Edge, Rect};

use crate::handle::OwnedWindow;

/// Private message Windows posts to us about appbar state changes (another appbar moved,
/// full-screen app appeared, auto-hide changed).
pub const WM_APPBAR_CALLBACK: u32 = WM_APP + 2;

/// `ABE_*` value for an edge.
fn edge_to_abe(edge: Edge) -> u32 {
    match edge {
        Edge::Top => ABE_TOP,
        Edge::Bottom => ABE_BOTTOM,
        Edge::Left => ABE_LEFT,
        Edge::Right => ABE_RIGHT,
    }
}

fn to_win(rect: Rect) -> RECT {
    RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    }
}

fn from_win(rect: RECT) -> Rect {
    Rect::new(rect.left, rect.top, rect.right, rect.bottom)
}

/// A registered appbar. Unregisters itself on drop.
pub struct AppBar {
    hwnd: HWND,
    edge: Edge,
    registered: bool,
    /// What Windows last granted. `ABM_SETPOS` notifies every appbar on the edge, and an
    /// appbar that re-sends it on every notification ping-pongs with Windows; seen after an
    /// Explorer restart. So it is only sent when the position would actually change.
    granted: std::cell::Cell<Option<Rect>>,
}

impl AppBar {
    /// Register `host` as an appbar on `edge`. Reserves no space yet — call `reserve`.
    pub fn register(host: &impl OwnedWindow, edge: Edge) -> Result<Self> {
        let hwnd = host.raw_hwnd().0;
        let mut data = data_for(hwnd, edge, None);
        data.uCallbackMessage = WM_APPBAR_CALLBACK;

        // SAFETY: `data` is fully initialised; ABM_NEW reads hWnd and uCallbackMessage.
        if unsafe { SHAppBarMessage(ABM_NEW, &mut data) } == 0 {
            bail!("SHAppBarMessage(ABM_NEW) refused to register the appbar");
        }
        debug!(?edge, "appbar registered");
        Ok(Self {
            hwnd,
            edge,
            registered: true,
            granted: std::cell::Cell::new(None),
        })
    }

    /// Reserve `thickness` physical pixels along our edge of the monitor the host window
    /// is on, and return the rectangle Windows actually gave us.
    ///
    /// The returned rectangle is authoritative: Windows moves it to avoid the taskbar and
    /// any other appbars, so the surface must position itself from this, never from its
    /// own arithmetic.
    pub fn reserve(&self, thickness: i32) -> Result<Rect> {
        let monitor = monitor_rect(self.hwnd)?;
        let proposed = self.edge.span(monitor, thickness);

        let mut data = data_for(self.hwnd, self.edge, Some(proposed));
        // SAFETY: `data` is fully initialised; ABM_QUERYPOS rewrites `rc` in place.
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
        }

        // ABM_QUERYPOS only slides the bar out of the way of others; it may leave the
        // thickness wrong, so pin it back before committing.
        let queried = from_win(data.rc);
        let final_rect = self.edge.pin_thickness(queried, thickness);
        if self.granted.get() == Some(final_rect) {
            return Ok(final_rect);
        }
        data.rc = to_win(final_rect);

        // SAFETY: as above; ABM_SETPOS commits `rc`.
        unsafe {
            SHAppBarMessage(ABM_SETPOS, &mut data);
        }

        let granted = from_win(data.rc);
        self.granted.set(Some(granted));
        debug!(?granted, ?proposed, "appbar space reserved");
        Ok(granted)
    }

    /// Give the space back. Idempotent; `Drop` calls it too.
    pub fn remove(&mut self) {
        if !self.registered {
            return;
        }
        let mut data = data_for(self.hwnd, self.edge, None);
        // SAFETY: `data` is fully initialised; ABM_REMOVE reads hWnd only.
        unsafe {
            SHAppBarMessage(ABM_REMOVE, &mut data);
        }
        self.registered = false;
        debug!(edge = ?self.edge, "appbar removed");
    }
}

impl Drop for AppBar {
    fn drop(&mut self) {
        // Leaving a reservation behind would shrink the user's desktop until reboot.
        self.remove();
    }
}

fn data_for(hwnd: HWND, edge: Edge, rect: Option<Rect>) -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: hwnd,
        uCallbackMessage: 0,
        uEdge: edge_to_abe(edge),
        rc: to_win(rect.unwrap_or(Rect::new(0, 0, 0, 0))),
        lParam: 0,
    }
}

/// Full bounds of the monitor a window is on — not the work area, because the work area
/// is what appbars shrink, and asking for it here would make the dock creep inward every
/// time it re-registered.
fn monitor_rect(hwnd: HWND) -> Result<Rect> {
    // SAFETY: `info` is zeroed and its cbSize set, as GetMonitorInfoW requires.
    unsafe {
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut info: MONITORINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<MONITORINFO>() as u32;
        if GetMonitorInfoW(monitor, &mut info) == 0 {
            bail!("GetMonitorInfoW failed");
        }
        Ok(from_win(info.rcMonitor))
    }
}
