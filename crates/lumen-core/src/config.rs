//! The single config file. Settings writes it, `lumen-shell` watches it and broadcasts
//! changes over IPC (`knowledge.md` §5).

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

use crate::paths;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Config {
    /// Bumped when the schema changes incompatibly; the loader migrates or backs up.
    pub schema: u32,
    pub general: General,
    pub dock: Dock,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    pub start_at_login: bool,
    /// `auto` follows the Windows theme.
    pub appearance: Appearance,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Auto,
    Light,
    Dark,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Dock {
    pub enabled: bool,
    pub position: DockPosition,
    pub icon_size: u32,
    pub magnification: bool,
    pub magnified_size: u32,
    pub autohide: bool,
    pub show_recents: bool,
    /// Pinned apps, by AppsFolder app ID, in dock order. IDs that are not installed are
    /// skipped, so one list works across machines.
    pub pinned: Vec<String>,
    /// Whether the Windows taskbar's pins have been copied into `pinned`. They are copied once,
    /// on first run, so the dock starts with the user's own apps. A config file from before
    /// this setting existed counts as done: its pins are the user's and must not be replaced.
    pub taskbar_imported: bool,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum DockPosition {
    Bottom,
    Left,
    Right,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            schema: 1,
            general: General::default(),
            dock: Dock::default(),
        }
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            start_at_login: true,
            appearance: Appearance::Auto,
        }
    }
}

impl Default for Dock {
    fn default() -> Self {
        Self {
            enabled: true,
            position: DockPosition::Bottom,
            icon_size: 48,
            magnification: true,
            magnified_size: 72,
            autohide: false,
            show_recents: true,
            pinned: default_pins(),
            taskbar_imported: false,
        }
    }
}

/// Stable app IDs of apps most Windows 11 installs have. Missing ones are skipped.
fn default_pins() -> Vec<String> {
    [
        "Microsoft.Windows.Explorer",
        "MSEdge",
        "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App",
        "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
        "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
        "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
        "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel",
    ]
    .into_iter()
    .map(String::from)
    .collect()
}

impl Config {
    /// Load the config, writing a default file if none exists. A malformed file is
    /// backed up next to itself rather than deleted, and defaults are used.
    pub fn load_or_create() -> Result<Self> {
        let path = paths::config_file()?;
        if !path.exists() {
            let config = Self::default();
            config.save()?;
            return Ok(config);
        }
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        match toml::from_str::<Self>(&text) {
            Ok(mut config) => {
                if !text.contains("taskbar_imported") {
                    config.dock.taskbar_imported = true;
                }
                Ok(config)
            }
            Err(err) => {
                let backup = path.with_extension("toml.bad");
                let _ = std::fs::rename(&path, &backup);
                tracing::error!(
                    error = %err,
                    backup = %backup.display(),
                    "config.toml was unreadable; moved it aside and using defaults"
                );
                let config = Self::default();
                config.save()?;
                Ok(config)
            }
        }
    }

    pub fn save(&self) -> Result<()> {
        let path = paths::config_file()?;
        let text = toml::to_string_pretty(self).context("serialising config")?;
        std::fs::write(&path, text).with_context(|| format!("writing {}", path.display()))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn defaults_round_trip_through_toml() {
        let config = Config::default();
        let text = toml::to_string_pretty(&config).unwrap();
        let back: Config = toml::from_str(&text).unwrap();
        assert_eq!(back.dock.icon_size, config.dock.icon_size);
        assert_eq!(back.general.appearance, Appearance::Auto);
    }

    #[test]
    fn unknown_keys_are_rejected_so_typos_are_visible() {
        let err = toml::from_str::<Config>("[dock]\nicon_sizee = 48\n");
        assert!(err.is_err());
    }

    #[test]
    fn an_older_config_without_pins_gets_the_defaults() {
        let config: Config = toml::from_str("[dock]\nicon_size = 56\n").unwrap();
        assert_eq!(config.dock.icon_size, 56);
        assert!(config
            .dock
            .pinned
            .contains(&"Microsoft.Windows.Explorer".to_string()));
    }

    #[test]
    fn a_new_config_imports_taskbar_pins_but_an_old_one_keeps_its_own() {
        assert!(!Config::default().dock.taskbar_imported);
        // `load_or_create` marks files that predate the setting as already imported; the
        // marker is the key's absence, so check the parse without it still defaults to false.
        let old: Config = toml::from_str("[dock]\npinned = [\"A\"]\n").unwrap();
        assert!(!old.dock.taskbar_imported);
        let new: Config = toml::from_str("[dock]\ntaskbar_imported = true\n").unwrap();
        assert!(new.dock.taskbar_imported);
    }

    #[test]
    fn missing_sections_fall_back_to_defaults() {
        let config: Config = toml::from_str("schema = 1\n").unwrap();
        assert!(config.dock.enabled);
    }
}
