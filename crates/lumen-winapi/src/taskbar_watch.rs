//! Being told when the Windows taskbar moves, without polling.
//!
//! The dock steps aside when the auto-hidden taskbar slides up (the user's choice over hiding
//! the taskbar entirely, so Start, the clock and the tray stay reachable until the menu bar
//! exists). An out-of-context WinEvent hook on `EVENT_OBJECT_LOCATIONCHANGE`, scoped to
//! Explorer's process, reports every step of the slide; anything else Explorer moves is
//! filtered out by window. Events arrive through the calling thread's message loop and are
//! queued as `SurfaceEvent::TaskbarMoved`.

use std::cell::Cell;

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetWindowThreadProcessId, EVENT_OBJECT_LOCATIONCHANGE, WINEVENT_OUTOFCONTEXT,
};

use crate::layered::{push, SurfaceEvent};

thread_local! {
    static TRAY: Cell<isize> = const { Cell::new(0) };
}

/// Watches the taskbar until dropped. Recreate it after an Explorer restart: the hook is tied
/// to the old Explorer process.
pub struct TaskbarWatch {
    hook: HWINEVENTHOOK,
}

impl TaskbarWatch {
    pub fn start() -> Result<Self> {
        let tray = crate::taskbar::tray_hwnd();
        if tray.is_null() {
            bail!("the taskbar is not present");
        }
        TRAY.with(|t| t.set(tray as isize));
        let mut pid = 0u32;
        // SAFETY: plain calls; `pid` is a local out-parameter, the hook is removed on drop.
        let hook = unsafe {
            GetWindowThreadProcessId(tray, &mut pid);
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                EVENT_OBJECT_LOCATIONCHANGE,
                std::ptr::null_mut(),
                Some(on_event),
                pid,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_null() {
            bail!("SetWinEventHook failed");
        }
        Ok(Self { hook })
    }
}

impl Drop for TaskbarWatch {
    fn drop(&mut self) {
        // SAFETY: our own hook, removed once.
        unsafe {
            UnhookWinEvent(self.hook);
        }
    }
}

unsafe extern "system" fn on_event(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // OBJID_WINDOW (0) / CHILDID_SELF (0): the window itself moved, not a part of it.
    if id_object == 0 && id_child == 0 && hwnd as isize == TRAY.with(|t| t.get()) {
        push(SurfaceEvent::TaskbarMoved);
    }
}
