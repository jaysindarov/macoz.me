//! Enumerating top-level windows and subscribing to shell events — `plan.md` Phase 1.
//!
//! This is the raw Win32 half of the window registry. The stateful half (tracking what
//! is open, mapping windows to apps, emitting changes) lives in `macoz-shell`, because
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
    DeregisterShellHookWindow, EnumWindows, FindWindowW, GetForegroundWindow, GetWindow,
    GetWindowLongPtrW, GetWindowTextLengthW, GetWindowTextW, GetWindowThreadProcessId, IsIconic,
    IsWindowVisible, PostMessageW, RegisterShellHookWindow, RegisterWindowMessageW,
    SetForegroundWindow, ShowWindow, GWL_EXSTYLE, GW_OWNER, SW_MINIMIZE, SW_RESTORE, WM_CLOSE,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
};

use macoz_core::window::{WindowId, WindowInfo};

use crate::handle::OwnedWindow;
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

/// Like [`list`], but also windows on *other virtual desktops*. DWM cloaks those with the
/// "shell" reason (`DWM_CLOAKED_SHELL`, 2); a cloak for any other reason is a ghost.
pub fn list_all_desktops() -> Vec<WindowInfo> {
    let mut found: Vec<WindowId> = Vec::new();
    // SAFETY: as in `list`.
    unsafe {
        EnumWindows(
            Some(collect_any_desktop),
            &mut found as *mut Vec<WindowId> as LPARAM,
        );
    }
    found.into_iter().filter_map(describe).collect()
}

unsafe extern "system" fn collect_any_desktop(hwnd: HWND, lparam: LPARAM) -> i32 {
    let found = &mut *(lparam as *mut Vec<WindowId>);
    if is_user_window_filtered(hwnd, true) {
        found.push(WindowId(hwnd as isize));
    }
    1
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
    is_user_window_filtered(hwnd, false)
}

unsafe fn is_user_window_filtered(hwnd: HWND, other_desktops: bool) -> bool {
    // A window on another desktop is not "visible" to IsWindowVisible's cloaking rules the
    // same way; it still has WS_VISIBLE, which is what this tests.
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
    if other_desktops {
        return cloak_reason(hwnd) & !2 == 0;
    }
    !is_cloaked(hwnd)
}

unsafe fn cloak_reason(hwnd: HWND) -> u32 {
    let mut cloaked: u32 = 0;
    DwmGetWindowAttribute(
        hwnd,
        DWMWA_CLOAKED as u32,
        &mut cloaked as *mut u32 as *mut std::ffi::c_void,
        std::mem::size_of::<u32>() as u32,
    );
    cloaked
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
pub fn subscribe_to_shell_events(host: &impl OwnedWindow) -> Result<u32> {
    // SAFETY: the HWND comes from a live window this process owns (`OwnedWindow`).
    if unsafe { RegisterShellHookWindow(host.raw_hwnd().0) } == 0 {
        bail!("RegisterShellHookWindow failed");
    }
    Ok(shell_hook_message())
}

/// Make sure `host` is registered for shell events, whether or not it already was.
///
/// Deregisters first (harmless when not registered), then registers. Use after anything
/// that might have disturbed the registration, such as an Explorer restart.
pub fn resubscribe_to_shell_events(host: &impl OwnedWindow) -> Result<u32> {
    // SAFETY: same window; deregistering an unregistered window is a no-op.
    unsafe {
        DeregisterShellHookWindow(host.raw_hwnd().0);
    }
    subscribe_to_shell_events(host)
}

/// The message id Windows uses for shell hook notifications.
pub fn shell_hook_message() -> u32 {
    let name = to_wide("SHELLHOOK");
    // SAFETY: `name` is NUL-terminated and outlives the call.
    unsafe { RegisterWindowMessageW(name.as_ptr()) }
}

/// The window's explicit AppUserModelID, from its property store.
///
/// This is how UWP and packaged-app windows identify their app: they all run inside
/// `ApplicationFrameHost.exe`, so the executable says nothing (`knowledge.md` §18). Classic
/// Win32 windows usually have no explicit ID; `None` then means "match by executable".
/// The calling thread must be in a COM apartment.
pub fn app_user_model_id(id: WindowId) -> Option<String> {
    use windows::Win32::Foundation::HWND as WinHwnd;
    use windows::Win32::Storage::EnhancedStorage::PKEY_AppUserModel_ID;
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc;
    use windows::Win32::UI::Shell::PropertiesSystem::{
        IPropertyStore, SHGetPropertyStoreForWindow,
    };

    // SAFETY: a stale HWND makes these calls fail, never dereference; the string the shell
    // allocates is freed with CoTaskMemFree on every path that receives one.
    unsafe {
        let store: IPropertyStore =
            SHGetPropertyStoreForWindow(WinHwnd(id.0 as *mut core::ffi::c_void)).ok()?;
        let value = store.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let text = PropVariantToStringAlloc(&value).ok()?;
        let result = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const core::ffi::c_void));
        result.filter(|s| !s.is_empty())
    }
}

/// The window that currently has the user's focus, if it is one we would list.
pub fn foreground() -> Option<WindowId> {
    // SAFETY: no arguments; a null result is handled.
    let hwnd = unsafe { GetForegroundWindow() };
    (!hwnd.is_null()).then_some(WindowId(hwnd as isize))
}

/// The centre of a window's rectangle in screen pixels, for deciding which monitor it is on.
/// Minimized windows have no useful position and give `None`.
pub fn center(id: WindowId) -> Option<(i32, i32)> {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;
    let hwnd = hwnd_of(id);
    // SAFETY: `r` is a local out-parameter; a stale HWND makes the call fail.
    unsafe {
        if IsIconic(hwnd) != 0 {
            return None;
        }
        let mut r: RECT = std::mem::zeroed();
        (GetWindowRect(hwnd, &mut r) != 0)
            .then_some(((r.left + r.right) / 2, (r.top + r.bottom) / 2))
    }
}

/// Bring a window to the front, restoring it first if it is minimized.
///
/// `SetForegroundWindow` only succeeds for the process that received the last input event,
/// which is the dock when the user has just clicked it, so call this from a click handler.
pub fn activate(id: WindowId) -> bool {
    let hwnd = hwnd_of(id);
    // SAFETY: a stale HWND makes these calls fail harmlessly.
    unsafe {
        if IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        SetForegroundWindow(hwnd) != 0
    }
}

/// Minimize a window, as clicking its taskbar button does when it is already in front.
pub fn minimize(id: WindowId) {
    // SAFETY: a stale HWND makes this a no-op.
    unsafe {
        ShowWindow(hwnd_of(id), SW_MINIMIZE);
    }
}

/// Ask a window to close, as its title-bar close button does. The app may still ask to save.
pub fn close(id: WindowId) -> bool {
    // SAFETY: a stale HWND makes this fail harmlessly.
    unsafe { PostMessageW(hwnd_of(id), WM_CLOSE, 0, 0) != 0 }
}

/// Post `WM_CLOSE` to the first top-level window of `class_name`. Returns false if there is
/// none. Used by the shell to stop the dock politely, so the dock can release its appbar
/// reservation; a hard kill would leave the screen edge reserved.
pub fn request_close(class_name: &str) -> bool {
    let class = to_wide(class_name);
    // SAFETY: `class` is NUL-terminated and outlives the call; a null result is handled.
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), std::ptr::null());
        !hwnd.is_null() && PostMessageW(hwnd, WM_CLOSE, 0, 0) != 0
    }
}

/// Is there a top-level window of this class?
pub fn window_exists(class_name: &str) -> bool {
    let class = to_wide(class_name);
    // SAFETY: `class` is NUL-terminated and outlives the call.
    unsafe { !FindWindowW(class.as_ptr(), std::ptr::null()).is_null() }
}

/// Every window of the program that owns `id` (same executable), for hiding or quitting an app
/// as a whole. Includes `id` itself.
pub fn windows_of_same_program(id: WindowId) -> Vec<WindowId> {
    let Some(exe) = info(id).and_then(|w| w.executable) else {
        return vec![id];
    };
    list()
        .into_iter()
        .filter(|w| {
            w.executable
                .as_deref()
                .is_some_and(|e| e.eq_ignore_ascii_case(&exe))
        })
        .map(|w| w.id)
        .collect()
}
