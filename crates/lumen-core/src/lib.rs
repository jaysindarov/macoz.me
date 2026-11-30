//! `lumen-core` — config, paths, logging, the restore ledger and the IPC schema.
//!
//! No `unsafe` lives here or in any crate but `lumen-winapi` (`knowledge.md` §4).

#![forbid(unsafe_code)]

pub mod config;
pub mod icon_cache;
pub mod ipc;
pub mod logging;
pub mod paths;
pub mod restore;

pub use config::Config;
pub use icon_cache::{CachedIcon, IconCache};
pub use restore::RestoreLedger;

/// Product name as it appears in paths, the tray tooltip and the installer.
pub const APP_NAME: &str = "Lumen";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
