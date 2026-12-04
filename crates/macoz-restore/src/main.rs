//! `macoz-restore` — the escape hatch (`knowledge.md` §11.3).
//!
//! Reverts every change in `%APPDATA%\Macoz\restore.json` and exits. It must keep
//! working when nothing else does, so it depends on as little as possible, never talks
//! to `macoz-shell`, and is safe to run twice.
//!
//! Run it from Explorer, from a terminal, or from Task Manager → Run new task.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use anyhow::Result;
use macoz_core::restore::Change;
use macoz_core::RestoreLedger;
use macoz_winapi::taskbar;

fn main() -> Result<()> {
    // A release build has no console of its own; print to the one that started us, if any.
    macoz_winapi::console::attach_parent();
    // `--quiet`: no message boxes (the uninstaller runs us and shows its own).
    let quiet = std::env::args().any(|a| a == "--quiet");
    let mut ledger = RestoreLedger::load()?;

    if ledger.is_empty() {
        let message = "Macoz has not changed anything on this system.\nNothing to restore.";
        println!("{message}");
        if !quiet {
            macoz_winapi::dialog::info("Macoz restore", message);
        }
        return Ok(());
    }

    let mut reverted: Vec<(String, String)> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for (id, change) in ledger.changes.clone() {
        match change {
            Change::TaskbarAutoHide { previous } => {
                let target = taskbar::TaskbarState { autohide: previous };
                match taskbar::restore(target) {
                    Ok(()) => {
                        reverted.push((id.clone(), format!("taskbar auto-hide = {previous}")))
                    }
                    Err(err) => skipped.push(format!("{id}: {err}")),
                }
            }
            // Macoz's look (theme, accent, cursors, sounds, wallpaper): put back below, all at once,
            // so Windows is told about the change a single time.
            Change::Registry { .. } => {}
            // Written by an early build as plain text; nothing writes it any more.
            Change::RegistryValue { .. } => {
                skipped.push(format!("{id}: old-format registry entry"))
            }
            // TODO(Phase 6): restore from the recorded backup.
            Change::File { .. } => skipped.push(format!("{id}: file (not yet)")),
        }
    }

    let before = ledger.changes.len();
    match macoz_winapi::look::revert_all(&mut ledger) {
        Ok(0) => {}
        Ok(n) => reverted.push((
            "windows look".to_string(),
            format!("{n} setting(s) put back (theme, accent, cursors, sounds, wallpaper)"),
        )),
        Err(err) => skipped.push(format!("windows look: {err}")),
    }
    let _ = before;

    // If nothing is acting as the shell (a black screen after a failed Full Shell Mode), start
    // Explorer so the person has a desktop right away.
    if !macoz_winapi::shellreg::shell_present() {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let started =
            std::process::Command::new(std::path::PathBuf::from(windir).join("explorer.exe"))
                .spawn()
                .is_ok();
        reverted.push((
            "desktop".to_string(),
            format!("no shell was running; Explorer started: {started}"),
        ));
    }

    // Only forget what actually came back. An entry we could not revert must survive, or
    // the user's original value is lost for good.
    for (id, _) in &reverted {
        // The look entries were forgotten one by one as they were reverted.
        ledger.forget(id)?;
    }

    let mut summary = format!("Restored {} change(s).", reverted.len());
    for (id, what) in &reverted {
        summary.push_str(&format!("\n  {id}: {what}"));
    }
    if !skipped.is_empty() {
        summary.push_str(&format!(
            "\n\n{} change(s) this build cannot revert yet:",
            skipped.len()
        ));
        for line in &skipped {
            summary.push_str(&format!("\n  {line}"));
        }
    }

    println!("{summary}");
    if !quiet {
        macoz_winapi::dialog::info("Macoz restore", &summary);
    }
    Ok(())
}
