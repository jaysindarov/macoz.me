//! `macoz-core` — config, paths, logging, the restore ledger and the IPC schema.
//!
//! No `unsafe` lives here or in any crate but `macoz-winapi` (`knowledge.md` §4).

#![forbid(unsafe_code)]

pub mod app_id;
pub mod automation;
pub mod bundle;
pub mod calc;
pub mod config;
pub mod crash;
pub mod desktop_icons;
pub mod dock;
pub mod fullshell;
pub mod geometry;
pub mod gesture;
pub mod guard;
pub mod i18n;
pub mod icon_art;
pub mod icon_cache;
pub mod ipc;
pub mod keys;
pub mod launchpad;
pub mod logging;
pub mod look;
pub mod managed;
pub mod menubar;
pub mod mission;
pub mod notifications;
pub mod panels;
pub mod paths;
pub mod pins;
pub mod pixels;
pub mod preview;
pub mod restore;
pub mod sdk;
pub mod search;
pub mod settings_model;
pub mod settings_ui;
pub mod sha256;
pub mod snap;
pub mod spaces;
pub mod startup;
pub mod stuck_rects;
pub mod text;
pub mod theme;
pub mod titlebar;
pub mod tray_items;
pub mod update;
pub mod weather;
pub mod widgets;
pub mod window;
pub mod window_registry;

pub use config::Config;
pub use geometry::{Edge, Rect};
pub use icon_cache::{CachedIcon, IconCache};
pub use restore::RestoreLedger;
pub use window::{ShellEvent, WindowId, WindowInfo};
pub use window_registry::{WindowRegistry, WindowSource};

/// Product name as it appears in paths, the tray tooltip and the installer.
pub const APP_NAME: &str = "Macoz";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
