//! Enumerating top-level windows and subscribing to shell events — `plan.md` Phase 1.
//!
//! This is the raw Win32 half of the window registry. The stateful half (tracking what
//! is open, mapping windows to apps, emitting changes) lives in `lumen-shell`, because
//! Phases 2, 4 and 5 all consume it and none of them should talk to Win32 directly.
//!
//! The non-obvious part is **cloaked windows**: UWP apps leave top-level HWNDs around
//! that are visible by every classic test but hidden by DWM. Anything that lists windows
//! without checking `DWMWA_CLOAKED` shows ghost entries (`knowledge.md` §6).

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, LPARAM, MAX_PATH};
use windows_sys::Win32::Graphics::Dwm::{DwmGetWindowAttribute, DWMWA_CLOAKED};
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    DeregisterShellHookWindow, EnumWindows, GetWindow, GetWindowLongPtrW, GetWindowTextLengthW,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindowVisible, RegisterShellHookWindow,
    RegisterWindowMessageW, GWL_EXSTYLE, GW_OWNER, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use lumen_core::window::{WindowId, WindowInfo};

use crate::tray::HostWindow;
use crate::wide::to_wide;

/// `HWND` for a window id. Private: a raw pointer never leaves this crate
/// (`knowledge.md` §4).
fn hwnd_of(id: WindowId) -> HWND {
    id.0 as HWND
}

/// Every window a user would consider "open", in Z-order, ghosts excluded.
pub fn list() -> Vec<WindowInfo> {
    let mut found: Vec<WindowId> = Vec::new();
    // SAFETY: the callback only pushes into `found`, which outlives the enumeration.
    unsafe {
        EnumWindows(Some(collect), &mut found as *mut Vec<WindowId> as LPARAM);
    }
    found.into_iter().filter_map(describe).collect()
}

unsafe extern "system" fn collect(hwnd: HWND, lparam: LPARAM) -> i32 {
    let found = &mut *(lparam as *mut Vec<WindowId>);
    if is_user_window(hwnd) {
        found.push(WindowId(hwnd as isize));
    }
    1 // keep going
}

/// The filter that separates "a window the user sees" from the hundreds of top-level
/// HWNDs Windows actually has open.
unsafe fn is_user_window(hwnd: HWND) -> bool {
    if IsWindowVisible(hwnd) == 0 {
        return false;
    }
    // Tool windows and owned windows are palettes, tooltips and dialogs, not apps.
    let ex_style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
    if ex_style & WS_EX_TOOLWINDOW != 0 || ex_style & WS_EX_NOACTIVATE != 0 {
        return false;
    }
    if !GetWindow(hwnd, GW_OWNER).is_null() {
        return false;
    }
    if GetWindowTextLengthW(hwnd) == 0 {
        return false;
    }
    !is_cloaked(hwnd)
}

/// DWM-cloaked windows are invisible even though every classic test says otherwise.
/// Mostly UWP ghosts and windows on other virtual desktops.
unsafe fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked: u32 = 0;
    let hr = DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    hr == 0 && cloaked != 0
}

/// Describe one window, or `None` if it is gone, hidden, cloaked, or not the kind of
/// window a user would call "open". Shell-hook events arrive before a window has its
/// title, so a `None` here is normal and means "ask again later".
pub fn info(id: WindowId) -> Option<WindowInfo> {
    // SAFETY: a stale HWND makes the filters fail rather than dereference.
    if !unsafe { is_user_window(hwnd_of(id)) } {
        return None;
    }
    describe(id)
}

fn describe(id: WindowId) -> Option<WindowInfo> {
    let hwnd = hwnd_of(id);
    // SAFETY: a stale HWND makes these calls fail or return 0; none of them dereference.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize + 1];
        let written = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        if written <= 0 {
            return None;
        }
        let title = String::from_utf16_lossy(&buf[..written as usize]);

        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);

        Some(WindowInfo {
            id,
            title,
            pid,
            executable: executable_of(pid),
            minimized: IsIconic(hwnd) != 0,
        })
    }
}

/// Full path of a process's executable. `None` when Windows refuses us, which happens
/// for elevated and protected processes and is not worth logging as an error.
pub fn executable_of(pid: u32) -> Option<String> {
    // SAFETY: the handle is closed on every path; the buffer length is passed by value.
    unsafe {
        let handle = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if handle.is_null() {
            return None;
        }
        let mut buf = vec![0u16; MAX_PATH as usize];
        let mut len = buf.len() as u32;
        // 0 = PROCESS_NAME_WIN32 (the Win32 path form, not the native \Device\ form).
        let ok = QueryFullProcessImageNameW(handle, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(handle);
        if ok == 0 || len == 0 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Shell hook notifications: window created, destroyed, activated, redrawn.
///
/// Registering makes Windows post `shell_hook_message()` to `host` for every top-level
/// window event, which is how the dock learns what is running without polling
/// (`knowledge.md` §6).
///
/// The registration belongs to the window system, not to Explorer, so it **survives an
/// Explorer restart** (verified on Windows 11 24H2: events kept arriving after explorer.exe
/// was killed and restarted). Registering an already-registered window fails, which is why
/// the restart path uses [`resubscribe_to_shell_events`] instead.
pub fn subscribe_to_shell_events(host: &HostWindow) -> Result<u32> {
    // SAFETY: the HWND comes from a live `HostWindow` we own.
    if unsafe { RegisterShellHookWindow(host.hwnd()) } == 0 {
        bail!("RegisterShellHookWindow failed");
    }
    Ok(shell_hook_message())
}

/// Make sure `host` is registered for shell events, whether or not it already was.
///
/// Deregisters first (harmless when not registered), then registers. Use after anything
/// that might have disturbed the registration, such as an Explorer restart.
pub fn resubscribe_to_shell_events(host: &HostWindow) -> Result<u32> {
    // SAFETY: same window; deregistering an unregistered window is a no-op.
    unsafe {
        DeregisterShellHookWindow(host.hwnd());
    }
    subscribe_to_shell_events(host)
}

/// The message id Windows uses for shell hook notifications.
pub fn shell_hook_message() -> u32 {
    let name = to_wide("SHELLHOOK");
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}
