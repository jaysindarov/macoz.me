//! Global hotkeys.
//!
//! Phase 0 registers exactly one: the panic hotkey from `knowledge.md` §11.5. It is
//! hardcoded, always registered, and restores the shell before quitting — the user must
//! always be able to get their desktop back.

use anyhow::{bail, Result};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};

use crate::tray::HostWindow;

/// Hotkey id for Ctrl+Alt+Shift+L — restore the shell and quit.
pub const HOTKEY_PANIC: i32 = 0x4C55; // 'LU'

const VK_L: u32 = 0x4C;

/// Register the panic hotkey against the host window. Failure is not fatal — another app
/// may already own the combination — but the caller should say so loudly.
pub fn register_panic(host: &HostWindow) -> Result<()> {
    // SAFETY: the HWND comes from a live `HostWindow` we own.
    let ok = unsafe {
        RegisterHotKey(
            host.hwnd(),
            HOTKEY_PANIC,
            MOD_CONTROL | MOD_ALT | MOD_SHIFT | MOD_NOREPEAT,
            VK_L,
        )
    };
    if ok == 0 {
        bail!("RegisterHotKey failed for Ctrl+Alt+Shift+L (already taken?)");
    }
    Ok(())
}

/// Best-effort release. Windows cleans up on process exit anyway.
pub fn unregister_panic(host: &HostWindow) {
    // SAFETY: same window; unregistering an id that was never registered is harmless.
    unsafe {
        UnregisterHotKey(host.hwnd(), HOTKEY_PANIC);
    }
}
