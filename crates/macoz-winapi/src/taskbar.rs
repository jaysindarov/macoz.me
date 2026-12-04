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
///
/// Only auto-hide is modelled. Since Windows 7 the taskbar is always on top: `ABM_GETSTATE`
/// no longer reports `ABS_ALWAYSONTOP` and `ABM_SETSTATE` ignores it. Modelling it anyway made
/// every state change log a "did not take the requested state" warning on real Windows 11.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct TaskbarState {
    pub autohide: bool,
}

impl TaskbarState {
    fn from_bits(bits: u32) -> Self {
        Self {
            autohide: bits & ABS_AUTOHIDE != 0,
        }
    }

    fn to_bits(self) -> u32 {
        // Keep sending ALWAYSONTOP: it is what Windows itself reports as the taskbar's mode
        // on old versions and is harmless on new ones.
        let mut bits = ABS_ALWAYSONTOP;
        if self.autohide {
            bits |= ABS_AUTOHIDE;
        }
        bits
    }
}

/// Is the real taskbar there at all? False while Explorer is restarting.
pub fn exists() -> bool {
    !tray_hwnd().is_null()
}

pub(crate) fn tray_hwnd() -> HWND {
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
    set_state(TaskbarState { autohide: true })
}

/// Put the taskbar back exactly as the user had it, durably.
///
/// The live change alone is not enough: Explorer persists taskbar state on its own schedule,
/// and on the first Windows run it reloaded an older saved "auto-hide on" after an unrelated
/// restart, long after Macoz had restored "off". So the saved setting is written too
/// (`macoz_core::stuck_rects`). A failure there is logged, not fatal: the live restore stands.
pub fn restore(previous: TaskbarState) -> Result<()> {
    set_state(previous)?;
    if let Err(err) = persist_autohide(previous.autohide) {
        warn!(error = %err, "live taskbar restored, but Explorer's saved setting was not updated");
    }
    Ok(())
}

const STUCK_RECTS_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\StuckRects3";

/// Write the auto-hide bit into Explorer's saved taskbar settings.
fn persist_autohide(on: bool) -> Result<()> {
    let current = crate::registry::read_binary(
        crate::registry::Root::CurrentUser,
        STUCK_RECTS_KEY,
        "Settings",
    )
    .ok_or_else(|| anyhow::anyhow!("StuckRects3\\Settings is missing"))?;
    if macoz_core::stuck_rects::autohide(&current) == Some(on) {
        return Ok(());
    }
    let updated = macoz_core::stuck_rects::with_autohide(&current, on).ok_or_else(|| {
        anyhow::anyhow!(
            "StuckRects3\\Settings is too short ({} bytes)",
            current.len()
        )
    })?;
    crate::registry::write_binary_current_user(STUCK_RECTS_KEY, "Settings", &updated)?;
    debug!(autohide = on, "Explorer's saved taskbar setting updated");
    Ok(())
}

/// Explorer's saved auto-hide setting, for diagnostics. `None` if unreadable.
pub fn saved_autohide() -> Option<bool> {
    crate::registry::read_binary(
        crate::registry::Root::CurrentUser,
        STUCK_RECTS_KEY,
        "Settings",
    )
    .and_then(|b| macoz_core::stuck_rects::autohide(&b))
}

/// `TaskbarCreated` is broadcast when Explorer restarts. Every tray icon and every
/// taskbar tweak is lost at that moment, so the shell re-applies its state on this
/// message (`plan.md` Phase 1, the Explorer-restart watchdog).
pub fn taskbar_created_message() -> u32 {
    let name = to_wide("TaskbarCreated");
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}

/// The taskbar's pinned apps as Explorer stores them (`Taskband\Favorites`), for
/// `macoz_core::pins::pins_from_taskband`. `None` if the user has never pinned anything.
pub fn pinned_apps_blob() -> Option<Vec<u8>> {
    crate::registry::read_binary(
        crate::registry::Root::CurrentUser,
        r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband",
        "Favorites",
    )
}

/// The taskbar window's rectangle in physical screen pixels, `None` while Explorer is down.
/// When auto-hidden it sits almost entirely below the screen, with a sliver left showing.
pub fn rect() -> Option<macoz_core::geometry::Rect> {
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let hwnd = tray_hwnd();
    if hwnd.is_null() {
        return None;
    }
    let mut r = RECT {
        left: 0,
        top: 0,
        right: 0,
        bottom: 0,
    };
    // SAFETY: `r` is a local out-parameter; a stale HWND makes the call fail.
    (unsafe { GetWindowRect(hwnd, &mut r) } != 0)
        .then(|| macoz_core::geometry::Rect::new(r.left, r.top, r.right, r.bottom))
}
