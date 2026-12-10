//! The restore ledger — `knowledge.md` §11.
//!
//! **Every system change Macoz makes is recorded here before it is made**, together with
//! the previous value. `macoz-restore.exe` replays this file in reverse to put the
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
    /// A registry value under `HKEY_CURRENT_USER` we wrote. The one machine-wide change, the
    /// opt-in folder icon, keeps its own record next to the icon (`folder_icons`), since any
    /// administrator may undo it. `previous: None` means the value did not exist and is deleted
    /// on restore.
    Registry {
        key: String,
        value: String,
        previous: Option<RegData>,
    },
    /// Windows taskbar auto-hide state we changed (`SHAppBarMessage`).
    TaskbarAutoHide { previous: bool },
    /// A file we replaced, backed up at `backup`.
    File {
        path: String,
        backup: Option<String>,
    },
}

/// A registry value with its type, so a restore puts back exactly what was there.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
#[serde(tag = "type", content = "data", rename_all = "snake_case")]
pub enum RegData {
    Dword(u32),
    Text(String),
    Binary(Vec<u8>),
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
            return Ok(Self {
                schema: 1,
                changes: BTreeMap::new(),
            });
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

    /// Record a change **before** making it, and flush it to disk immediately — a crash
    /// between recording and changing must still leave us able to undo.
    pub fn record(&mut self, id: impl Into<String>, change: Change) -> Result<()> {
        if self.stage(id, change) {
            self.save()?;
        }
        Ok(())
    }

    /// Insert without touching the disk. Returns `true` when this id was new.
    ///
    /// Keeps the **first** recorded value for an id: that is the state the user actually
    /// started with, and re-recording must never overwrite it with our own value.
    pub fn stage(&mut self, id: impl Into<String>, change: Change) -> bool {
        use std::collections::btree_map::Entry;
        match self.changes.entry(id.into()) {
            Entry::Vacant(slot) => {
                slot.insert(change);
                true
            }
            Entry::Occupied(_) => false,
        }
    }

    /// Drop a change once it has actually been reverted. Keeping it would make
    /// `macoz-restore` try to undo something that is already undone.
    pub fn forget(&mut self, id: &str) -> Result<()> {
        if self.changes.remove(id).is_some() {
            self.save()?;
        }
        Ok(())
    }

    pub fn get(&self, id: &str) -> Option<&Change> {
        self.changes.get(id)
    }

    pub fn is_empty(&self) -> bool {
        self.changes.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_the_users_original_value() {
        let mut ledger = RestoreLedger::default();
        let original = Change::TaskbarAutoHide { previous: false };
        let ours = Change::TaskbarAutoHide { previous: true };

        assert!(ledger.stage("taskbar.autohide", original.clone()));
        // Recording again must not overwrite what the user started with.
        assert!(!ledger.stage("taskbar.autohide", ours));
        assert_eq!(ledger.changes["taskbar.autohide"], original);
    }

    #[test]
    fn typed_registry_changes_round_trip() {
        let mut ledger = RestoreLedger::default();
        ledger.stage(
            "look.theme.AppsUseLightTheme",
            Change::Registry {
                key: r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize".into(),
                value: "AppsUseLightTheme".into(),
                previous: Some(RegData::Dword(1)),
            },
        );
        ledger.stage(
            "look.theme.AccentPalette",
            Change::Registry {
                key: "K".into(),
                value: "AccentPalette".into(),
                previous: Some(RegData::Binary(vec![1, 2, 3])),
            },
        );
        ledger.stage(
            "look.cursor.Arrow",
            Change::Registry {
                key: "K".into(),
                value: "Arrow".into(),
                previous: None,
            },
        );
        let back: RestoreLedger =
            serde_json::from_str(&serde_json::to_string(&ledger).unwrap()).unwrap();
        assert_eq!(back.changes, ledger.changes);
    }

    #[test]
    fn round_trips_through_json() {
        let mut ledger = RestoreLedger {
            schema: 1,
            changes: Default::default(),
        };
        ledger.stage(
            "theme.apps_use_light",
            Change::RegistryValue {
                root: "HKCU".into(),
                key: r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize".into(),
                value: "AppsUseLightTheme".into(),
                previous: Some("1".into()),
            },
        );
        let text = serde_json::to_string(&ledger).unwrap();
        let back: RestoreLedger = serde_json::from_str(&text).unwrap();
        assert_eq!(back.changes.len(), 1);
    }
}
