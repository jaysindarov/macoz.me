//! Registering Macoz as the Windows shell for this user (`plan.md` Phase 9, Full Shell Mode).
//!
//! `HKCU\Software\Microsoft\Windows NT\CurrentVersion\Winlogon\Shell` names the program Windows
//! starts at sign-in in place of `explorer.exe`. We point it at `macoz-guard.exe`, never at the
//! shell itself, so a shell that cannot start never leaves a black screen (`macoz_core::guard`).
//! The write goes through the restore ledger first, with the value it replaces, like every other
//! system change; `macoz-restore` and [`disable`] put it back.

use std::path::Path;

use anyhow::{Context, Result};
use macoz_core::restore::{Change, RegData};
use macoz_core::RestoreLedger;

use crate::registry;

const KEY: &str = r"Software\Microsoft\Windows NT\CurrentVersion\Winlogon";
const VALUE: &str = "Shell";
pub const LEDGER_ID: &str = "shell.winlogon";

/// Is a per-user shell registered?
pub fn is_enabled() -> bool {
    registry::read_typed(KEY, VALUE).is_some()
}

/// The command line registered as this user's shell, if any.
pub fn registered() -> Option<String> {
    match registry::read_typed(KEY, VALUE)? {
        RegData::Text(t) => Some(t),
        _ => None,
    }
}

/// Make `guard_exe` this user's shell from the next sign-in. Recorded in the ledger first.
pub fn enable(guard_exe: &Path) -> Result<()> {
    let mut ledger = RestoreLedger::load()?;
    let previous = registry::read_typed(KEY, VALUE);
    ledger.record(
        LEDGER_ID,
        Change::Registry {
            key: KEY.into(),
            value: VALUE.into(),
            previous,
        },
    )?;
    let command = format!("\"{}\"", guard_exe.display());
    registry::write_typed(KEY, VALUE, &RegData::Text(command))
        .context("writing the Winlogon shell value")
}

/// Put the shell back to what it was (normally: nothing, so Windows uses Explorer). Returns
/// whether anything was undone.
pub fn disable() -> Result<bool> {
    let mut ledger = RestoreLedger::load()?;
    crate::look::revert_prefix("shell.", &mut ledger)
}

/// Is Windows in Safe Mode? (Windows ignores a custom shell there; so does the guard.)
pub fn safe_mode() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CLEANBOOT};
    // SAFETY: plain value call.
    unsafe { GetSystemMetrics(SM_CLEANBOOT) != 0 }
}

/// Is Macoz itself the shell right now (Full Shell Mode: the taskbar window belongs to
/// `macoz-shell.exe`)?
pub fn full_shell_running() -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};
    let class = crate::wide::to_wide("Shell_TrayWnd");
    // SAFETY: `class` outlives the call; `pid` is a local out-parameter.
    let pid = unsafe {
        let h = FindWindowW(class.as_ptr(), std::ptr::null());
        if h.is_null() {
            return false;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(h, &mut pid);
        pid
    };
    crate::window_list::executable_of(pid)
        .is_some_and(|p| p.to_ascii_lowercase().ends_with("macoz-shell.exe"))
}

/// Is there a taskbar window right now, i.e. is some shell (Explorer or ours) running?
pub fn shell_present() -> bool {
    crate::window_list::window_exists("Shell_TrayWnd")
}
