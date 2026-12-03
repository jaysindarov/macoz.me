//! Reading and writing the clipboard's text, for Spotlight's clipboard history and "Copy".
//!
//! Content that a password manager marks as private (`ExcludeClipboardContentFromMonitorProcessing`,
//! the same flag Windows' own clipboard history honours) is never read.

use std::ptr::null_mut;

use windows_sys::Win32::System::DataExchange::{
    CloseClipboard, EmptyClipboard, GetClipboardData, IsClipboardFormatAvailable, OpenClipboard,
    RegisterClipboardFormatW, SetClipboardData,
};
use windows_sys::Win32::System::Memory::{GlobalAlloc, GlobalLock, GlobalUnlock, GMEM_MOVEABLE};

use crate::wide::to_wide;

const CF_UNICODETEXT: u32 = 13;

/// Open the clipboard, retrying briefly: another program may hold it for a few milliseconds.
fn open(owner: *mut core::ffi::c_void) -> bool {
    for _ in 0..8 {
        // SAFETY: plain call; the caller closes on success.
        if unsafe { OpenClipboard(owner) } != 0 {
            return true;
        }
        std::thread::sleep(std::time::Duration::from_millis(15));
    }
    false
}

/// Has the program that put this on the clipboard asked for it not to be recorded?
fn is_private() -> bool {
    let name = to_wide("ExcludeClipboardContentFromMonitorProcessing");
    // SAFETY: NUL-terminated name; the format query has no other requirements.
    unsafe {
        let format = RegisterClipboardFormatW(name.as_ptr());
        format != 0 && IsClipboardFormatAvailable(format) != 0
    }
}

/// The clipboard's text, unless it is empty, not text, or marked private.
pub fn read_text() -> Option<String> {
    if !open(null_mut()) {
        return None;
    }
    // SAFETY: the clipboard is open until `CloseClipboard`; the handle's memory is locked only
    // while copying, and read up to its NUL.
    let text = unsafe {
        let mut out = None;
        if IsClipboardFormatAvailable(CF_UNICODETEXT) != 0 && !is_private() {
            let handle = GetClipboardData(CF_UNICODETEXT);
            if !handle.is_null() {
                let ptr = GlobalLock(handle) as *const u16;
                if !ptr.is_null() {
                    let mut len = 0;
                    while *ptr.add(len) != 0 && len < 1_000_000 {
                        len += 1;
                    }
                    out = Some(String::from_utf16_lossy(std::slice::from_raw_parts(
                        ptr, len,
                    )));
                    GlobalUnlock(handle);
                }
            }
        }
        CloseClipboard();
        out
    };
    text.filter(|t| !t.trim().is_empty())
}

/// Replace the clipboard's contents with `text`.
pub fn write_text(text: &str) -> bool {
    let wide = to_wide(text);
    if !open(null_mut()) {
        return false;
    }
    // SAFETY: `GlobalAlloc` memory is filled, then ownership passes to the clipboard on a
    // successful `SetClipboardData`; on failure it is leaked at worst, which Windows reclaims.
    unsafe {
        EmptyClipboard();
        let bytes = wide.len() * 2;
        let mem = GlobalAlloc(GMEM_MOVEABLE, bytes);
        let ok = if mem.is_null() {
            false
        } else {
            let dst = GlobalLock(mem) as *mut u16;
            if dst.is_null() {
                false
            } else {
                std::ptr::copy_nonoverlapping(wide.as_ptr(), dst, wide.len());
                GlobalUnlock(mem);
                !SetClipboardData(CF_UNICODETEXT, mem).is_null()
            }
        };
        CloseClipboard();
        ok
    }
}
