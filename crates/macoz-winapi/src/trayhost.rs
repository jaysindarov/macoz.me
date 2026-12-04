//! The taskbar window Macoz provides in Full Shell Mode (`plan.md` Phase 9).
//!
//! Programs find the shell by looking for a top-level window of class `Shell_TrayWnd` and talk to
//! it with `WM_COPYDATA`: appbars (`SHAppBarMessage`) and notification-area icons
//! (`Shell_NotifyIcon`) both arrive that way. With Explorer gone, this window is what they find.
//! It decodes nothing itself: it hands each message to a handler (`macoz-shell`) and returns what
//! the handler says, because the sender waits for that answer.

use std::cell::RefCell;

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::DataExchange::COPYDATASTRUCT;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, PostMessageW, RegisterClassW, RegisterWindowMessageW,
    HWND_BROADCAST, WM_COPYDATA, WNDCLASSW, WS_EX_TOOLWINDOW, WS_POPUP,
};

use crate::handle::{OwnedWindow, RawHwnd, Sealed};
use crate::wide::to_wide;

/// One `WM_COPYDATA` message.
pub struct CopyData {
    /// `COPYDATASTRUCT::dwData`: 0 for appbar messages, 1 for notification-icon messages.
    pub kind: usize,
    pub bytes: Vec<u8>,
}

/// Decides the answer to a message (the `LRESULT` the sender gets back).
pub type Handler = Box<dyn FnMut(&CopyData) -> isize>;

thread_local! {
    static HANDLER: RefCell<Option<Handler>> = const { RefCell::new(None) };
}

pub struct TrayHost {
    hwnd: HWND,
}

impl Sealed for TrayHost {}

impl OwnedWindow for TrayHost {
    fn raw_hwnd(&self) -> RawHwnd {
        RawHwnd(self.hwnd)
    }
}

impl TrayHost {
    /// Create the window. Fails (without side effects) if another `Shell_TrayWnd` already exists,
    /// i.e. Explorer is running: two shells must never share a session.
    pub fn create(handler: Handler) -> Result<Self> {
        if crate::window_list::window_exists("Shell_TrayWnd") {
            bail!("a taskbar window already exists (Explorer is running)");
        }
        HANDLER.with(|h| *h.borrow_mut() = Some(handler));
        let class = to_wide("Shell_TrayWnd");
        // SAFETY: standard class registration and window creation; buffers outlive the calls.
        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinstance;
            wc.lpszClassName = class.as_ptr();
            if RegisterClassW(&wc) == 0 {
                bail!("RegisterClassW failed for Shell_TrayWnd");
            }
            CreateWindowExW(
                WS_EX_TOOLWINDOW,
                class.as_ptr(),
                to_wide("").as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() {
            bail!("CreateWindowExW failed for Shell_TrayWnd");
        }
        Ok(Self { hwnd })
    }

    /// Tell every program the taskbar exists (they re-add their notification icons on it).
    pub fn broadcast_created(&self) {
        let name = to_wide("TaskbarCreated");
        // SAFETY: plain registered-message broadcast; the name is NUL-terminated.
        unsafe {
            let msg = RegisterWindowMessageW(name.as_ptr());
            PostMessageW(HWND_BROADCAST, msg, 0, 0);
        }
    }
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if msg == WM_COPYDATA && lparam != 0 {
        let cds = &*(lparam as *const COPYDATASTRUCT);
        let bytes = if cds.lpData.is_null() || cds.cbData == 0 {
            Vec::new()
        } else {
            std::slice::from_raw_parts(cds.lpData as *const u8, cds.cbData as usize).to_vec()
        };
        let data = CopyData {
            kind: cds.dwData,
            bytes,
        };
        // A message sent to us while the handler is already running (it can happen while the handler waits on another
        // program) must not panic on the borrow: answer "not handled" and let the sender try again.
        let answer = HANDLER.with(|h| {
            h.try_borrow_mut()
                .ok()
                .and_then(|mut slot| slot.as_mut().map(|f| f(&data)))
        });
        if let Some(a) = answer {
            return a;
        }
    }
    DefWindowProcW(hwnd, msg, wparam, lparam)
}

/// Answer an appbar request that expects a rectangle back: Windows gave the sender's
/// `APPBARDATA` to us in shared memory; write `rect` into it.
pub fn write_appbar_rect(shared: u32, pid: u32, rect: macoz_core::geometry::Rect) -> bool {
    use windows_sys::Win32::UI::Shell::{SHLockShared, SHUnlockShared};
    if shared == 0 {
        return false;
    }
    // SAFETY: the handle and process id come from the request; SHLockShared maps the block
    // (or fails), and the rectangle sits at offset 16 of the 40-byte APPBARDATA it holds.
    unsafe {
        let p = SHLockShared(shared as usize as *mut _, pid) as *mut u8;
        if p.is_null() {
            return false;
        }
        let r = p.add(16) as *mut i32;
        r.write_unaligned(rect.left);
        r.add(1).write_unaligned(rect.top);
        r.add(2).write_unaligned(rect.right);
        r.add(3).write_unaligned(rect.bottom);
        SHUnlockShared(p.cast());
    }
    true
}

/// Set the work area (where maximized windows go) of the monitor containing `rect`.
pub fn set_work_area(rect: macoz_core::geometry::Rect) -> bool {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        PostMessageW, SystemParametersInfoW, HWND_BROADCAST, SPI_SETWORKAREA, WM_SETTINGCHANGE,
    };
    let mut r = RECT {
        left: rect.left,
        top: rect.top,
        right: rect.right,
        bottom: rect.bottom,
    };
    // SAFETY: `r` is a live local RECT. The change is announced with a posted broadcast instead of
    // `SPIF_SENDCHANGE`: that one waits for every window, including programs that are at this moment waiting for
    // us to answer an appbar message, and the two would block each other.
    unsafe {
        let ok = SystemParametersInfoW(SPI_SETWORKAREA, 0, &mut r as *mut RECT as *mut _, 0) != 0;
        if ok {
            PostMessageW(
                HWND_BROADCAST,
                WM_SETTINGCHANGE,
                SPI_SETWORKAREA as usize,
                0,
            );
        }
        ok
    }
}

/// Does this (32-bit) window handle still name a window?
pub fn window_alive(hwnd: u32) -> bool {
    // SAFETY: plain value call; a stale handle returns false.
    unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsWindow(hwnd as usize as HWND) != 0 }
}

/// Deliver a mouse message to a notification icon's owner, the way the taskbar does, and let it
/// take the foreground (it will usually open a menu or a window).
pub fn send_tray_callback(hwnd: u32, callback: u32, wparam: usize, lparam: isize) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, GetWindowThreadProcessId, SendNotifyMessageW,
    };
    let h = hwnd as usize as HWND;
    // SAFETY: plain calls on a window handle we were given; a stale one makes them fail.
    unsafe {
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
        SendNotifyMessageW(h, callback, wparam, lparam) != 0
    }
}
