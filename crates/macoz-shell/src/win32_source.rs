//! The Win32 implementation of [`WindowSource`].
//!
//! All it does is bridge `macoz-core`'s platform-independent registry to the real
//! enumeration in `macoz-winapi`. Keeping this seam means the registry's logic — focus
//! tracking, late-titled windows, Explorer-restart resync — is tested without Windows,
//! and only this ten-line adapter is not.

use macoz_core::window::{WindowId, WindowInfo};
use macoz_core::WindowSource;
use macoz_winapi::window_list;

pub struct Win32Windows;

impl WindowSource for Win32Windows {
    fn list(&self) -> Vec<WindowInfo> {
        window_list::list()
    }

    fn info(&self, id: WindowId) -> Option<WindowInfo> {
        window_list::info(id)
    }
}
