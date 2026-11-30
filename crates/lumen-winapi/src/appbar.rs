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

use crate::tray::HostWindow;

/// Private message Windows posts to us about appbar state changes (another appbar moved,
/// full-screen app appeared, auto-hide changed).
pub const WM_APPBAR_CALLBACK: u32 = WM_APP + 2;

/// Which screen edge a surface owns. The dock takes bottom/left/right; the menu bar
/// takes top (Phase 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    fn as_abe(self) -> u32 {
        match self {
            Edge::Top => ABE_TOP,
            Edge::Bottom => ABE_BOTTOM,
            Edge::Left => ABE_LEFT,
            Edge::Right => ABE_RIGHT,
        }
    }
}

/// A rectangle in physical screen pixels. Our own type so no Win32 struct leaks out of
/// this crate (`knowledge.md` §4).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }

    fn to_win(self) -> RECT {
        RECT {
            left: self.left,
            top: self.top,
            right: self.right,
            bottom: self.bottom,
        }
    }

    fn from_win(rect: RECT) -> Self {
        Self {
            left: rect.left,
            top: rect.top,
            right: rect.right,
            bottom: rect.bottom,
        }
    }
}

/// A registered appbar. Unregisters itself on drop.
pub struct AppBar {
    hwnd: HWND,
    edge: Edge,
    registered: bool,
}

impl AppBar {
    /// Register `host` as an appbar on `edge`. Reserves no space yet — call `reserve`.
    pub fn register(host: &HostWindow, edge: Edge) -> Result<Self> {
        let mut data = data_for(host.hwnd(), edge, None);
        data.uCallbackMessage = WM_APPBAR_CALLBACK;

        // SAFETY: `data` is fully initialised; ABM_NEW reads hWnd and uCallbackMessage.
        if unsafe { SHAppBarMessage(ABM_NEW, &mut data) } == 0 {
            bail!("SHAppBarMessage(ABM_NEW) refused to register the appbar");
        }
        debug!(?edge, "appbar registered");
        Ok(Self {
            hwnd: host.hwnd(),
            edge,
            registered: true,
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
        let proposed = self.span(monitor, thickness);

        let mut data = data_for(self.hwnd, self.edge, Some(proposed));
        // SAFETY: `data` is fully initialised; ABM_QUERYPOS rewrites `rc` in place.
        unsafe {
            SHAppBarMessage(ABM_QUERYPOS, &mut data);
        }

        // ABM_QUERYPOS only slides the bar out of the way of others; it may leave the
        // thickness wrong, so pin it back before committing.
        let queried = Rect::from_win(data.rc);
        let final_rect = self.pin_thickness(queried, thickness);
        data.rc = final_rect.to_win();

        // SAFETY: as above; ABM_SETPOS commits `rc`.
        unsafe {
            SHAppBarMessage(ABM_SETPOS, &mut data);
        }

        let granted = Rect::from_win(data.rc);
        debug!(?granted, ?proposed, "appbar space reserved");
        Ok(granted)
    }

    /// The full-span rectangle we would like, before Windows has its say.
    fn span(&self, monitor: Rect, thickness: i32) -> Rect {
        match self.edge {
            Edge::Top => Rect {
                bottom: monitor.top + thickness,
                ..monitor
            },
            Edge::Bottom => Rect {
                top: monitor.bottom - thickness,
                ..monitor
            },
            Edge::Left => Rect {
                right: monitor.left + thickness,
                ..monitor
            },
            Edge::Right => Rect {
                left: monitor.right - thickness,
                ..monitor
            },
        }
    }

    fn pin_thickness(&self, rect: Rect, thickness: i32) -> Rect {
        match self.edge {
            Edge::Top => Rect {
                bottom: rect.top + thickness,
                ..rect
            },
            Edge::Bottom => Rect {
                top: rect.bottom - thickness,
                ..rect
            },
            Edge::Left => Rect {
                right: rect.left + thickness,
                ..rect
            },
            Edge::Right => Rect {
                left: rect.right - thickness,
                ..rect
            },
        }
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
        uEdge: edge.as_abe(),
        rc: rect
            .unwrap_or(Rect {
                left: 0,
                top: 0,
                right: 0,
                bottom: 0,
            })
            .to_win(),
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
        Ok(Rect::from_win(info.rcMonitor))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect {
        left: 0,
        top: 0,
        right: 1920,
        bottom: 1080,
    };

    fn bar(edge: Edge) -> AppBar {
        AppBar {
            hwnd: std::ptr::null_mut(),
            edge,
            registered: false,
        }
    }

    #[test]
    fn bottom_edge_spans_the_width_and_hugs_the_bottom() {
        let rect = bar(Edge::Bottom).span(MONITOR, 72);
        assert_eq!(
            rect,
            Rect {
                left: 0,
                top: 1008,
                right: 1920,
                bottom: 1080
            }
        );
        assert_eq!(rect.height(), 72);
        assert_eq!(rect.width(), 1920);
    }

    #[test]
    fn left_edge_spans_the_height() {
        let rect = bar(Edge::Left).span(MONITOR, 80);
        assert_eq!(
            rect,
            Rect {
                left: 0,
                top: 0,
                right: 80,
                bottom: 1080
            }
        );
    }

    #[test]
    fn thickness_is_pinned_after_windows_slides_the_bar() {
        // Windows moved us up to make room for the taskbar and squashed us.
        let slid = Rect {
            left: 0,
            top: 960,
            right: 1920,
            bottom: 1000,
        };
        let pinned = bar(Edge::Bottom).pin_thickness(slid, 72);
        assert_eq!(pinned.height(), 72);
        assert_eq!(pinned.bottom, 1000);
    }
}
