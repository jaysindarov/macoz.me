//! Global hotkeys.
//!
//! Phase 0 registers exactly one: the panic hotkey from `knowledge.md` §11.5. It is
//! hardcoded, always registered, and restores the shell before quitting — the user must
//! always be able to get their desktop back.

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};

/// Hotkey id for Ctrl+Alt+Shift+L — restore the shell and quit.
pub const HOTKEY_PANIC: i32 = 0x4C55; // 'LU'

const VK_L: u32 = 0x4C;

/// Register the panic hotkey against `hwnd`. Failure is logged by the caller but is not
/// fatal: another app may already own the combination.
pub fn register_panic(hwnd: HWND) -> Result<()> {
    // SAFETY: `hwnd` is a window we created and still own.
    let ok = unsafe {
        RegisterHotKey(
            hwnd,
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
pub fn unregister_panic(hwnd: HWND) {
    // SAFETY: same window; unregistering an unregistered id is harmless.
    unsafe {
        UnregisterHotKey(hwnd, HOTKEY_PANIC);
    }
}
