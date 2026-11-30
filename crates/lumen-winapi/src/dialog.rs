//! The few dialogs Lumen shows with Windows' own UI: the unsupported-Windows message
//! and the about/diagnostics box. Everything else is drawn by our own surfaces.

use std::ptr::null_mut;

use windows_sys::Win32::UI::WindowsAndMessaging::{
    MessageBoxW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK,
};

use crate::wide::to_wide;

pub fn info(title: &str, text: &str) {
    show(title, text, MB_OK | MB_ICONINFORMATION);
}

pub fn error(title: &str, text: &str) {
    show(title, text, MB_OK | MB_ICONERROR);
}

fn show(title: &str, text: &str, style: u32) {
    let title = to_wide(title);
    let text = to_wide(text);
    // SAFETY: both buffers are NUL-terminated and outlive the call.
    unsafe {
        MessageBoxW(null_mut(), text.as_ptr(), title.as_ptr(), style);
    }
}
