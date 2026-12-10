//! The few dialogs Macoz shows with Windows' own UI: the unsupported-Windows message
//! and the about/diagnostics box. Everything else is drawn by our own surfaces.

use std::ptr::null_mut;

use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, IDYES, MB_DEFBUTTON2, MB_ICONERROR, MB_ICONINFORMATION, MB_ICONQUESTION, MB_OK,
    MB_SETFOREGROUND, MB_TOPMOST, MB_YESNO,
};

use crate::wide::to_wide;

/// Topmost and foreground, like [`confirm`]: Macoz's own windows are topmost layered surfaces,
/// and an ordinary message box opened from one comes up hidden behind it.
pub fn info(title: &str, text: &str) {
    show(
        title,
        text,
        MB_OK | MB_ICONINFORMATION | MB_SETFOREGROUND | MB_TOPMOST,
    );
}

pub fn error(title: &str, text: &str) {
    show(
        title,
        text,
        MB_OK | MB_ICONERROR | MB_SETFOREGROUND | MB_TOPMOST,
    );
}

/// Ask a yes/no question; the default button is No, so a stray Enter does nothing. The box is
/// topmost and foreground: it is asked from a surface that is never in front itself.
pub fn confirm(title: &str, text: &str) -> bool {
    show(
        title,
        text,
        MB_YESNO | MB_ICONQUESTION | MB_DEFBUTTON2 | MB_SETFOREGROUND | MB_TOPMOST,
    ) == IDYES
}

fn show(title: &str, text: &str, style: u32) -> i32 {
    let title = to_wide(title);
    let text = to_wide(text);
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe { MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), style) }
}
