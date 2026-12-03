//! Session and power actions for the Lumen menu. Each is one deliberate user request, asked
//! for by name in a menu; the menu bar asks for confirmation before the ones that close programs.

use std::os::windows::process::CommandExt;
use std::process::Command;

use anyhow::{Context, Result};

/// Do not flash a console window for the helper programs below.
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

fn run(program: &str, args: &[&str]) -> Result<()> {
    Command::new(program)
        .args(args)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn()
        .with_context(|| format!("starting {program}"))?;
    Ok(())
}

/// Lock the session, as Win+L does.
pub fn lock_screen() -> bool {
    // SAFETY: no arguments; returns non-zero on success.
    unsafe { windows_sys::Win32::System::Shutdown::LockWorkStation() != 0 }
}

/// Put the PC to sleep (not hibernate: hibernation is asked for by passing 1).
pub fn sleep() -> bool {
    // SAFETY: plain value arguments; returns non-zero on success.
    unsafe { windows_sys::Win32::System::Power::SetSuspendState(0, 0, 0) != 0 }
}

/// Restart now. The caller has asked the user first.
pub fn restart() -> Result<()> {
    run("shutdown.exe", &["/r", "/t", "0"])
}

/// Shut down now. The caller has asked the user first.
pub fn shut_down() -> Result<()> {
    run("shutdown.exe", &["/s", "/t", "0"])
}

/// Log the user out now. The caller has asked the user first.
pub fn log_out() -> Result<()> {
    run("shutdown.exe", &["/l"])
}
