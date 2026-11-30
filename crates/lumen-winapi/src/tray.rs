//! Hidden host window + notification-area icon + context menu + message loop.
//!
//! Phase 0's only visible surface. It exists so the user can always reach "restore the
//! Windows shell and quit" (`knowledge.md` §11), and so later phases have a host window
//! for hotkeys, shell-hook messages and `TaskbarCreated` handling.

use std::cell::RefCell;
use std::ptr::{null, null_mut};

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyMenu, DestroyWindow,
    DispatchMessageW, GetCursorPos, GetMessageW, LoadIconW, PostQuitMessage, RegisterClassW,
    SetForegroundWindow, TrackPopupMenu, TranslateMessage, CW_USEDEFAULT, IDI_APPLICATION,
    MF_SEPARATOR, MF_STRING, MSG, TPM_RETURNCMD, TPM_RIGHTBUTTON, WM_APP, WM_DESTROY, WM_HOTKEY,
    WM_RBUTTONUP, WNDCLASSW, WS_OVERLAPPED,
};

use crate::hotkey::HOTKEY_PANIC;
use crate::wide::{copy_into, to_wide};

/// Private window message the tray icon posts back to us.
const WM_TRAY: u32 = WM_APP + 1;

const MENU_QUIT: usize = 1;
const MENU_RESTORE_AND_QUIT: usize = 2;
const MENU_ABOUT: usize = 3;

/// Something the user did. Drained by the caller after each message pump turn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayEvent {
    /// Quit normally (shell state is restored either way).
    Quit,
    /// Panic hotkey or "restore and quit": get the user's desktop back, now.
    RestoreAndQuit,
    /// Show the about/diagnostics dialog.
    About,
}

thread_local! {
    static EVENTS: RefCell<Vec<TrayEvent>> = const { RefCell::new(Vec::new()) };
}

fn push(event: TrayEvent) {
    EVENTS.with(|e| e.borrow_mut().push(event));
}

/// Take everything queued since the last call.
pub fn drain_events() -> Vec<TrayEvent> {
    EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

/// The hidden window that owns our hotkeys and the tray icon.
pub struct HostWindow {
    hwnd: HWND,
}

impl HostWindow {
    pub fn create(class_name: &str) -> Result<Self> {
        let class = to_wide(class_name);
        let title = to_wide("Lumen");

        // SAFETY: standard window creation; all pointers outlive the calls.
        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(null());
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinstance;
            wc.lpszClassName = class.as_ptr();

            if RegisterClassW(&wc) == 0 {
                bail!("RegisterClassW failed for {class_name}");
            }

            CreateWindowExW(
                0,
                class.as_ptr(),
                title.as_ptr(),
                WS_OVERLAPPED,
                CW_USEDEFAULT,
                CW_USEDEFAULT,
                0,
                0,
                null_mut(),
                null_mut(),
                hinstance,
                null_mut(),
            )
        };

        if hwnd.is_null() {
            bail!("CreateWindowExW failed");
        }
        Ok(Self { hwnd })
    }

    /// Deliberately **not** `pub`: a raw `HWND` never leaves this crate
    /// (`knowledge.md` §4).
    pub(crate) fn hwnd(&self) -> HWND {
        self.hwnd
    }
}

impl Drop for HostWindow {
    fn drop(&mut self) {
        // SAFETY: our own window; destroying twice is prevented by Drop semantics.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

/// The notification-area icon. Removed from the tray when dropped.
pub struct TrayIcon {
    data: NOTIFYICONDATAW,
}

impl TrayIcon {
    pub fn add(host: &HostWindow, tooltip: &str) -> Result<Self> {
        // SAFETY: zeroed POD, then every field we rely on is set below.
        let mut data: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        data.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        data.hWnd = host.hwnd();
        data.uID = 1;
        data.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        data.uCallbackMessage = WM_TRAY;
        // SAFETY: IDI_APPLICATION is a built-in resource id, not a pointer we own.
        data.hIcon = unsafe { LoadIconW(null_mut(), IDI_APPLICATION) };
        copy_into(&mut data.szTip, tooltip);

        // SAFETY: `data` is fully initialised and stays alive in `self`.
        if unsafe { Shell_NotifyIconW(NIM_ADD, &data) } == 0 {
            bail!("Shell_NotifyIconW(NIM_ADD) failed");
        }
        Ok(Self { data })
    }
}

impl Drop for TrayIcon {
    fn drop(&mut self) {
        // SAFETY: removing our own icon by the same hWnd/uID pair.
        unsafe {
            Shell_NotifyIconW(NIM_DELETE, &self.data);
        }
    }
}

/// Pump one message. Returns `false` once the queue has quit (`WM_QUIT`).
pub fn pump_one() -> bool {
    // SAFETY: standard message loop against our own thread's queue.
    unsafe {
        let mut msg: MSG = std::mem::zeroed();
        match GetMessageW(&mut msg, null_mut(), 0, 0) {
            0 => false,
            -1 => false, // error: treat as quit rather than spinning
            _ => {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
                true
            }
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_TRAY => {
            if lparam as u32 == WM_RBUTTONUP {
                show_menu(hwnd);
            }
            0
        }
        WM_HOTKEY => {
            if wparam as i32 == HOTKEY_PANIC {
                push(TrayEvent::RestoreAndQuit);
            }
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

unsafe fn show_menu(hwnd: HWND) {
    let menu = CreatePopupMenu();
    if menu.is_null() {
        return;
    }
    let about = to_wide("About Lumen…");
    let restore = to_wide("Restore Windows shell and quit");
    let quit = to_wide("Quit Lumen");

    AppendMenuW(menu, MF_STRING, MENU_ABOUT, about.as_ptr());
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_RESTORE_AND_QUIT, restore.as_ptr());
    AppendMenuW(menu, MF_STRING, MENU_QUIT, quit.as_ptr());

    let mut point = std::mem::zeroed();
    GetCursorPos(&mut point);
    // Required so the menu dismisses when the user clicks elsewhere.
    SetForegroundWindow(hwnd);

    let cmd = TrackPopupMenu(
        menu,
        TPM_RIGHTBUTTON | TPM_RETURNCMD,
        point.x,
        point.y,
        0,
        hwnd,
        null(),
    );
    DestroyMenu(menu);

    match cmd as usize {
        MENU_QUIT => push(TrayEvent::Quit),
        MENU_RESTORE_AND_QUIT => push(TrayEvent::RestoreAndQuit),
        MENU_ABOUT => push(TrayEvent::About),
        _ => {}
    }
}
