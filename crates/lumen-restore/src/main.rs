//! `lumen-restore` — the escape hatch (`knowledge.md` §11.3).
//!
//! Reverts every change in `%APPDATA%\Lumen\restore.json` and exits. It must keep
//! working when nothing else does, so it depends on as little as possible, never talks
//! to `lumen-shell`, and is safe to run twice.
//!
//! Run it from Explorer, from a terminal, or from Task Manager → Run new task.

#![forbid(unsafe_code)]

use anyhow::Result;
use lumen_core::restore::Change;
use lumen_core::RestoreLedger;
use lumen_winapi::taskbar;

fn main() -> Result<()> {
    let mut ledger = RestoreLedger::load()?;

    if ledger.is_empty() {
        let message = "Lumen has not changed anything on this system.\nNothing to restore.";
        println!("{message}");
        lumen_winapi::dialog::info("Lumen restore", message);
        return Ok(());
    }

    let mut reverted: Vec<(String, String)> = Vec::new();
    let mut skipped: Vec<String> = Vec::new();

    for (id, change) in ledger.changes.clone() {
        match change {
            Change::TaskbarAutoHide { previous } => {
                let target = taskbar::TaskbarState {
                    autohide: previous,
                    always_on_top: true,
                };
                match taskbar::restore(target) {
                    Ok(()) => {
                        reverted.push((id.clone(), format!("taskbar auto-hide = {previous}")))
                    }
                    Err(err) => skipped.push(format!("{id}: {err}")),
                }
            }
            // TODO(Phase 6): registry write-back through lumen-winapi.
            Change::RegistryValue { .. } => skipped.push(format!("{id}: registry (not yet)")),
            // TODO(Phase 6): restore from the recorded backup.
            Change::File { .. } => skipped.push(format!("{id}: file (not yet)")),
        }
    }

    // Only forget what actually came back. An entry we could not revert must survive, or
    // the user's original value is lost for good.
    for (id, _) in &reverted {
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
    lumen_winapi::dialog::info("Lumen restore", &summary);
    Ok(())
}
