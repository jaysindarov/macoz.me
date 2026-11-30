//! The restore ledger — `knowledge.md` §11.
//!
//! **Every system change Lumen makes is recorded here before it is made**, together with
//! the previous value. `lumen-restore.exe` replays this file in reverse to put the
//! machine back exactly as it was, and must work even when nothing else starts.

use std::collections::BTreeMap;

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths;

/// One reversible system change.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Change {
    /// A registry value we overwrote. `previous: None` means the value did not exist.
    RegistryValue {
        root: String,
        key: String,
        value: String,
        previous: Option<String>,
    },
    /// Windows taskbar auto-hide state we changed (`SHAppBarMessage`).
    TaskbarAutoHide { previous: bool },
    /// A file we replaced, backed up at `backup`.
    File { path: String, backup: Option<String> },
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RestoreLedger {
    pub schema: u32,
    /// Keyed so re-recording the same change keeps the **oldest** previous value, which
    /// is the one the user actually started with.
    pub changes: BTreeMap<String, Change>,
}

impl RestoreLedger {
    pub fn load() -> Result<Self> {
        let path = paths::restore_file()?;
        if !path.exists() {
            return Ok(Self { schema: 1, changes: BTreeMap::new() });
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        serde_json::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        let path = paths::restore_file()?;
        let text = serde_json::to_string_pretty(self).context("serialising the restore ledger")?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
    }

    /// Record a change **before** making it. Keeps the first recorded `previous` value
    /// for a given id, so repeated writes never lose the user's original state.
    pub fn record(&mut self, id: impl Into<String>, change: Change) -> Result<()> {
        let id = id.into();
        if !self.changes.contains_key(&id) {
            self.changes.insert(id, change);
            self.save()?;
        }
        Ok(())
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}
