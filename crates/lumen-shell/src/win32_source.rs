//! The Win32 implementation of [`WindowSource`].
//!
//! All it does is bridge `lumen-core`'s platform-independent registry to the real
//! enumeration in `lumen-winapi`. Keeping this seam means the registry's logic — focus
//! tracking, late-titled windows, Explorer-restart resync — is tested without Windows,
//! and only this ten-line adapter is not.

use lumen_core::window::{WindowId, WindowInfo};
use lumen_core::WindowSource;
use lumen_winapi::window_list;

pub struct Win32Windows;

impl WindowSource for Win32Windows {
    fn list(&self) -> Vec<WindowInfo> {
        window_list::list()
    }

    fn info(&self, id: WindowId) -> Option<WindowInfo> {
        window_list::info(id)
    }
}
