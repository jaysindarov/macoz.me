//! "Any window this process owns", without a raw `HWND` leaving the crate.
//!
//! Safe APIs such as shell-hook subscription and appbar registration need a window, and
//! more than one Macoz window type can provide it (the shell's hidden host window, the
//! dock's layered window). They take `&impl OwnedWindow`. The trait is sealed, so only this
//! crate's own window types implement it, and its handle type is opaque outside the crate
//! (`knowledge.md` §4: no raw pointer crosses the `macoz-winapi` boundary).

use windows_sys::Win32::Foundation::HWND;

mod private {
    pub trait Sealed {}
}
pub(crate) use private::Sealed;

/// A handle that can only be opened inside `macoz-winapi`.
pub struct RawHwnd(pub(crate) HWND);

/// A window owned by this process and created by `macoz-winapi`.
pub trait OwnedWindow: private::Sealed {
    #[doc(hidden)]
    fn raw_hwnd(&self) -> RawHwnd;
}

/// Let `message` reach `window` even from a less-privileged process.
///
/// Windows' UI Privilege Isolation blocks registered messages sent by a lower-integrity
/// process to a higher-integrity one. Explorer runs at medium integrity, so when Macoz runs
/// elevated, Explorer's `TaskbarCreated` broadcast never arrives and an Explorer restart goes
/// unnoticed. Found on the first Windows run: the elevated dock missed the broadcast that the
/// shell (whose tray icon apparently earns an exemption) received.
pub fn allow_message_from_lower_privilege(window: &impl OwnedWindow, message: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{ChangeWindowMessageFilterEx, MSGFLT_ALLOW};
    if message == 0 {
        return false;
    }
    // SAFETY: our own live window; a null CHANGEFILTERSTRUCT is permitted.
    unsafe {
        ChangeWindowMessageFilterEx(
            window.raw_hwnd().0,
            message,
            MSGFLT_ALLOW,
            std::ptr::null_mut(),
        ) != 0
    }
}
