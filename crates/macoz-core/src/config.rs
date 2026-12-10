//! The single config file. Settings writes it, `macoz-shell` watches it and broadcasts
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
    pub menubar: MenuBar,
    pub panels: Panels,
    pub spotlight: Spotlight,
    pub windows: Windows,
}

/// Search (Spotlight) and the apps view (`plan.md` Phase 4).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Spotlight {
    pub enabled: bool,
    /// The key that opens search, as `ctrl+space`, `alt+space`, `win+shift+s` ...
    pub hotkey: String,
    /// Opens Launchpad (the app grid). Empty turns the hotkey off.
    pub launchpad_hotkey: String,
    /// Web search address with `{}` for the words; empty turns the web row off.
    pub web_search_url: String,
    /// Fetch exchange rates for currency conversion (sends only the currency codes). Off by default.
    pub currency_rates: bool,
    /// Keep a short history of copied text so it can be searched. Off clears it and stops recording.
    pub clipboard_history: bool,
    /// Remember what you open so it ranks first. Stays on this PC.
    pub learn_from_usage: bool,
}

impl Default for Spotlight {
    fn default() -> Self {
        Self {
            enabled: true,
            hotkey: "ctrl+space".to_string(),
            launchpad_hotkey: "ctrl+alt+space".to_string(),
            web_search_url: crate::search::DEFAULT_WEB_TEMPLATE.to_string(),
            currency_rates: false,
            clipboard_history: true,
            learn_from_usage: true,
        }
    }
}

/// Window management (`plan.md` Phase 5). Each feature has its own switch so a Windows
/// update or an anti-cheat conflict can be answered by turning one thing off.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Windows {
    pub enabled: bool,
    /// Snap with Ctrl+Alt+arrows and friends (`snap::default_bindings`).
    pub snap_hotkeys: bool,
    /// Dragging a window to a screen edge snaps it, with a ghost preview.
    pub drag_to_snap: bool,
    /// Space between snapped windows and the screen edge, in logical pixels.
    pub gap: i32,
    /// How close to the edge (logical pixels) a drag counts as "at the edge".
    pub edge: i32,
    /// Paint other programs' title bars to match Macoz's appearance (Windows 11, no injection).
    pub recolor_titlebars: bool,
    /// macOS window buttons: red/yellow/green on the focused window, in place of Windows'
    /// minimize/maximize/close (classic title bars also get a macOS bar with a centred title).
    /// See `titlebar`. Ctrl+Alt+Shift+T turns them off for the session.
    pub traffic_lights: bool,
    /// The material behind other programs' title bars and frames (Windows 11 22H2 and later).
    /// Needs `recolor_titlebars`; older builds ignore it.
    pub backdrop: Backdrop,
    /// Programs that never get traffic lights or recoloured title bars (`"game.exe"`).
    pub blocklist: Vec<String>,
    /// The window switcher. Windows keeps Alt+Tab for itself, so the default is Alt+`;
    /// hold the modifier and press the key to cycle, let go to switch.
    pub switcher: bool,
    pub switcher_hotkey: String,
    /// Answer Alt+Tab itself instead of Windows. Needs a low-level keyboard hook, which some
    /// anti-cheat software dislikes, so it is off unless you turn it on.
    pub takeover_alt_tab: bool,
    /// Mission Control (all windows) and App Exposé (the front program's windows).
    pub mission_hotkey: String,
    pub expose_hotkey: String,
    /// Touchpad gestures from a precision touchpad. Does nothing when there is none.
    pub gestures: bool,
    /// What each screen corner does when the pointer rests there. Off unless set.
    pub corner_top_left: CornerAction,
    pub corner_top_right: CornerAction,
    pub corner_bottom_left: CornerAction,
    pub corner_bottom_right: CornerAction,
    /// How long the pointer must rest in a corner, in milliseconds.
    pub corner_dwell_ms: u32,
}

/// A Windows 11 window backdrop.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum Backdrop {
    /// Leave the program's own.
    #[default]
    None,
    Mica,
    Acrylic,
    Tabbed,
}

/// What a hot corner does.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "snake_case")]
pub enum CornerAction {
    #[default]
    None,
    MissionControl,
    Expose,
    Launchpad,
    Search,
}

impl Default for Windows {
    fn default() -> Self {
        Self {
            enabled: true,
            snap_hotkeys: true,
            drag_to_snap: true,
            gap: 0,
            edge: 8,
            recolor_titlebars: false,
            traffic_lights: true,
            backdrop: Backdrop::None,
            blocklist: Vec::new(),
            switcher: true,
            switcher_hotkey: "alt+grave".to_string(),
            takeover_alt_tab: false,
            mission_hotkey: "ctrl+alt+m".to_string(),
            expose_hotkey: "ctrl+alt+e".to_string(),
            gestures: true,
            corner_top_left: CornerAction::None,
            corner_top_right: CornerAction::None,
            corner_bottom_left: CornerAction::None,
            corner_bottom_right: CornerAction::None,
            corner_dwell_ms: 300,
        }
    }
}

/// Control Center and Notification Center (`plan.md` Phase 3).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Panels {
    pub enabled: bool,
}

impl Default for Panels {
    fn default() -> Self {
        Self { enabled: true }
    }
}

/// The menu bar along the top edge (`plan.md` Phase 2).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MenuBar {
    pub enabled: bool,
    /// Clock style. `None` follows Windows' own setting.
    pub clock_24h: Option<bool>,
    /// Show other apps' notification-area icons in the bar. It follows Explorer's internals and
    /// can break on a Windows update; off leaves the bar as it was.
    pub tray_mirror: bool,
    /// Programs whose tray icon is not mirrored, by file name (`"OneDrive.exe"`).
    pub hidden_tray_icons: Vec<String>,
    /// Let apps add status items and menus to the bar through the SDK pipe (`macoz_core::sdk`).
    pub plugins: bool,
    /// Plugins the person has allowed, as `id|program path` (see `sdk::approval_key`).
    pub approved_plugins: Vec<String>,
    /// Which monitor the bar is on (`primary`, or `focused` to follow the window in front).
    pub monitor: DockMonitor,
    /// Slide the bar away until the pointer touches the top edge.
    pub autohide: bool,
}

impl Default for MenuBar {
    fn default() -> Self {
        Self {
            enabled: true,
            clock_24h: None,
            tray_mirror: true,
            hidden_tray_icons: Vec::new(),
            plugins: true,
            approved_plugins: Vec::new(),
            monitor: DockMonitor::Primary,
            autohide: false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct General {
    pub start_at_login: bool,
    /// `auto` follows the Windows theme; `schedule` is dark between sunset and sunrise at
    /// `latitude`/`longitude`.
    pub appearance: Appearance,
    /// Accent colour as `#rrggbb`; empty leaves Windows' own.
    pub accent: String,
    /// Push the appearance and accent into Windows itself (apps, taskbar, title bars). Off until
    /// asked: it changes system settings, all of which `macoz-restore` puts back.
    pub apply_to_windows: bool,
    /// Where the sun rises, for `appearance = "schedule"`. Typed in; Macoz never asks Windows
    /// for the location here.
    pub latitude: Option<f32>,
    pub longitude: Option<f32>,
    /// Macoz's own original cursor set. Opt-in; reversible.
    pub system_cursors: bool,
    /// Macoz's own original sound scheme. Opt-in; reversible.
    pub system_sounds: bool,
    /// Macoz's own original wallpaper. Opt-in; reversible.
    pub wallpaper: bool,
    /// Macoz's own icon look in the dock, Launchpad, Spotlight, desktop and switcher: original
    /// artwork for system apps, folders and the Trash, every other app on a rounded tile
    /// (`icon_art`). Windows' own Recycle Bin icon follows too (`look::icon_writes`).
    pub macoz_icons: bool,
    /// Macoz's folder icon in File Explorer and on Windows' desktop, for every account on the
    /// PC. Needs administrator rights, so it is off until the person turns it on and says yes to
    /// Windows' prompt; this records the choice, the machine holds the state
    /// (`folder_icons::is_on`).
    pub folder_icons_everywhere: bool,
    /// Folders opened from the dock, desktop, Spotlight and Launchpad open in Macoz's Finder
    /// window (Windows' own file view in a macOS frame) instead of File Explorer.
    pub finder: bool,
    /// `auto` follows Windows' language; or a code such as `en`, `uz`.
    pub language: String,
    /// The first-run walkthrough has been shown.
    pub onboarded: bool,
    /// Animations: `auto` follows Windows' "Animation effects", `on` always, `off` never.
    pub animations: AnimationSetting,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum AnimationSetting {
    #[default]
    Auto,
    On,
    Off,
}

#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Appearance {
    Auto,
    Light,
    Dark,
    Schedule,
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
    /// Which monitor the dock is on.
    pub monitor: DockMonitor,
}

/// Where the dock goes on a multi-monitor setup.
#[derive(Debug, Clone, Copy, Serialize, Deserialize, PartialEq, Eq, Default)]
#[serde(rename_all = "lowercase")]
pub enum DockMonitor {
    /// Always the primary monitor.
    #[default]
    Primary,
    /// The monitor of the window in front: the dock follows your work.
    Focused,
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
            schema: SCHEMA,
            general: General::default(),
            dock: Dock::default(),
            menubar: MenuBar::default(),
            panels: Panels::default(),
            spotlight: Spotlight::default(),
            windows: Windows::default(),
        }
    }
}

impl AnimationSetting {
    /// Should Macoz animate? `windows_on` is Windows' own "Animation effects" switch.
    pub fn enabled(self, windows_on: bool) -> bool {
        match self {
            AnimationSetting::Auto => windows_on,
            AnimationSetting::On => true,
            AnimationSetting::Off => false,
        }
    }
}

impl Default for General {
    fn default() -> Self {
        Self {
            start_at_login: true,
            appearance: Appearance::Auto,
            accent: String::new(),
            apply_to_windows: false,
            latitude: None,
            longitude: None,
            system_cursors: false,
            system_sounds: false,
            wallpaper: false,
            macoz_icons: true,
            folder_icons_everywhere: false,
            finder: true,
            language: "auto".to_string(),
            onboarded: false,
            animations: AnimationSetting::Auto,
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
            monitor: DockMonitor::Primary,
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

/// Current schema. 2: the macOS window buttons left "experimental" and are on by default.
pub const SCHEMA: u32 = 2;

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
        match Self::parse(&text) {
            Ok(config) => Ok(config),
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

    /// Parse config text. A file that predates `taskbar_imported` counts as already imported:
    /// its pins are the user's and an import must never replace them.
    pub fn parse(text: &str) -> Result<Self> {
        let mut config = toml::from_str::<Self>(text).context("parsing config.toml")?;
        if !text.contains("taskbar_imported") {
            config.dock.taskbar_imported = true;
        }
        // Before schema 2 the window buttons were an off-by-default experiment; a saved `false`
        // there was the default, not a choice, so files from then get them like a new install.
        if config.schema < 2 {
            config.windows.traffic_lights = true;
            config.schema = SCHEMA;
        }
        Ok(config)
    }

    /// Read the config as it is on disk, touching nothing. Unlike `load_or_create` it never
    /// moves a malformed file aside: for a running program that re-reads the file while the
    /// user is editing it, a typo must mean "keep the settings I have", not "lose the file".
    pub fn read_existing() -> Result<Self> {
        let path = paths::config_file()?;
        let text = std::fs::read_to_string(&path)
            .with_context(|| format!("reading {}", path.display()))?;
        Self::parse(&text)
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
    fn animation_setting_follows_windows_only_on_auto() {
        assert!(AnimationSetting::Auto.enabled(true));
        assert!(!AnimationSetting::Auto.enabled(false));
        assert!(AnimationSetting::On.enabled(false));
        assert!(!AnimationSetting::Off.enabled(true));
    }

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
    fn parse_reports_errors_and_marks_old_files_imported() {
        assert!(Config::parse("[dock]\nmonitor = \\x27focused\\x27\n").is_err());
        assert!(Config::parse("[dock]\nicon_sizee = 1\n").is_err());
        assert!(
            Config::parse("[dock]\nicon_size = 50\n")
                .unwrap()
                .dock
                .taskbar_imported
        );
        assert!(
            !Config::parse("[dock]\ntaskbar_imported = false\n")
                .unwrap()
                .dock
                .taskbar_imported
        );
        let text = "[dock]\nmonitor = \"focused\"\n";
        assert_eq!(
            Config::parse(text).unwrap().dock.monitor,
            DockMonitor::Focused
        );
    }

    #[test]
    fn schema_1_files_get_the_window_buttons() {
        let old = "schema = 1\n[windows]\ntraffic_lights = false\n";
        let config = Config::parse(old).unwrap();
        assert!(config.windows.traffic_lights);
        assert_eq!(config.schema, SCHEMA);
        // A choice made after the change is kept.
        let new = "schema = 2\n[windows]\ntraffic_lights = false\n";
        assert!(!Config::parse(new).unwrap().windows.traffic_lights);
    }

    #[test]
    fn missing_sections_fall_back_to_defaults() {
        let config: Config = toml::from_str("schema = 1\n").unwrap();
        assert!(config.dock.enabled);
    }
}
