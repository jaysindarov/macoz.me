//! Windows taskbar coexistence — `plan.md` Phase 1, `knowledge.md` §6, §11.1.
//!
//! **We never kill `explorer.exe`.** The taskbar is put into auto-hide so the dock can
//! own the screen edge, and it is always put back. Explorer owns the desktop, wallpaper,
//! Alt-Tab and drag-and-drop; killing it is how shell replacements ruin people's days.

use anyhow::{bail, Result};
use tracing::{debug, warn};
use windows_sys::Win32::Foundation::{HWND, LPARAM, RECT};
use windows_sys::Win32::UI::Shell::{
    SHAppBarMessage, ABM_GETSTATE, ABM_SETSTATE, ABS_ALWAYSONTOP, ABS_AUTOHIDE, APPBARDATA,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, RegisterWindowMessageW};

use crate::wide::to_wide;

/// The real taskbar's window class. Secondary-monitor taskbars use
/// `Shell_SecondaryTrayWnd`, but on Windows 11 they follow the primary's auto-hide
/// state, so setting it once is enough.
const TRAY_CLASS: &str = "Shell_TrayWnd";

/// What the taskbar was doing before we touched it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskbarState {
    pub autohide: bool,
    pub always_on_top: bool,
}

impl TaskbarState {
    fn from_bits(bits: u32) -> Self {
        Self {
            autohide: bits & ABS_AUTOHIDE != 0,
            always_on_top: bits & ABS_ALWAYSONTOP != 0,
        }
    }

    fn to_bits(self) -> u32 {
        let mut bits = 0;
        if self.autohide {
            bits |= ABS_AUTOHIDE;
        }
        if self.always_on_top {
            bits |= ABS_ALWAYSONTOP;
        }
        bits
    }
}

/// Is the real taskbar there at all? False while Explorer is restarting.
pub fn exists() -> bool {
    !tray_hwnd().is_null()
}

fn tray_hwnd() -> HWND {
    let class = to_wide(TRAY_CLASS);
    // SAFETY: `class` is NUL-terminated and outlives the call; a null result is handled.
    unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }
}

fn appbar_data() -> APPBARDATA {
    APPBARDATA {
        cbSize: std::mem::size_of::<APPBARDATA>() as u32,
        hWnd: tray_hwnd(),
        uCallbackMessage: 0,
        uEdge: 0,
        rc: RECT {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        },
        lParam: 0 as LPARAM,
    }
}

/// Read the taskbar's current auto-hide / always-on-top state.
pub fn state() -> TaskbarState {
    let mut data = appbar_data();
    // SAFETY: `data` is fully initialised and `ABM_GETSTATE` only reads it.
    let bits = unsafe { SHAppBarMessage(ABM_GETSTATE, &mut data) } as u32;
    TaskbarState::from_bits(bits)
}

/// Set the taskbar state. Returns the state it had beforehand, which the caller **must**
/// record in the restore ledger before calling this.
pub fn set_state(next: TaskbarState) -> Result<TaskbarState> {
    if !exists() {
        bail!("the Windows taskbar is not present (is Explorer restarting?)");
    }
    let previous = state();

    let mut data = appbar_data();
    data.lParam = next.to_bits() as LPARAM;
    // SAFETY: `data` is fully initialised; `ABM_SETSTATE` reads `lParam` and `hWnd`.
    unsafe {
        SHAppBarMessage(ABM_SETSTATE, &mut data);
    }

    let applied = state();
    if applied != next {
        warn!(?next, ?applied, "taskbar did not take the requested state");
    }
    debug!(?previous, ?applied, "taskbar state changed");
    Ok(previous)
}

/// Auto-hide the taskbar so our dock can own the screen edge.
pub fn hide() -> Result<TaskbarState> {
    set_state(TaskbarState {
        autohide: true,
        always_on_top: true,
    })
}

/// Put the taskbar back exactly as the user had it.
pub fn restore(previous: TaskbarState) -> Result<()> {
    set_state(previous)?;
    Ok(())
}

/// `TaskbarCreated` is broadcast when Explorer restarts. Every tray icon and every
/// taskbar tweak is lost at that moment, so the shell re-applies its state on this
/// message (`plan.md` Phase 1, the Explorer-restart watchdog).
pub fn taskbar_created_message() -> u32 {
    let name = to_wide("TaskbarCreated");
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}
