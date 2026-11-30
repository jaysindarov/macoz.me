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

fn main() -> Result<()> {
    let ledger = RestoreLedger::load()?;

    if ledger.is_empty() {
        let message = "Lumen has not changed anything on this system.\nNothing to restore.";
        println!("{message}");
        lumen_winapi::dialog::info("Lumen restore", message);
        return Ok(());
    }

    let mut reverted = 0usize;
    let mut skipped = Vec::new();

    for (id, change) in &ledger.changes {
        match change {
            // TODO(Phase 1): `SHAppBarMessage(ABM_SETSTATE)` back to the previous state.
            Change::TaskbarAutoHide { .. } => skipped.push(id.clone()),
            // TODO(Phase 6): registry write-back through lumen-winapi.
            Change::RegistryValue { .. } => skipped.push(id.clone()),
            // TODO(Phase 6): restore from the recorded backup.
            Change::File { .. } => skipped.push(id.clone()),
        }
    }

    let summary = format!(
        "Restored {reverted} change(s).\n{} change(s) are not revertible by this build yet:\n{}",
        skipped.len(),
        skipped.join("\n")
    );
    println!("{summary}");
    lumen_winapi::dialog::info("Lumen restore", &summary);

    // Keep the ledger until every entry can actually be reverted — losing it would lose
    // the user's original values.
    let _ = &mut reverted;
    Ok(())
}
