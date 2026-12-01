//! Where Lumen keeps its things. Everything is per-user; nothing is written to
//! `Program Files` at runtime.

use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::BaseDirs;

/// `%APPDATA%\Lumen` on Windows (`~/Library/Application Support/Lumen` when the host tests run
/// on macOS).
///
/// Deliberately not `directories::ProjectDirs`: on Windows that nests as
/// `%APPDATA%\<org>\<app>\data`, which put everything in `%APPDATA%\Lumen\Lumen\data` while
/// every document, and `lumen-restore`'s instructions, pointed at `%APPDATA%\Lumen`. Found on
/// the first real Windows run.
pub fn data_dir() -> Result<PathBuf> {
    let dir = BaseDirs::new()
        .context("could not resolve the per-user application data directory")?
        .data_dir()
        .join(crate::APP_NAME);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// `%APPDATA%\Lumen\config.toml` — the single config file, hot-reloaded.
pub fn config_file() -> Result<PathBuf> {
    Ok(data_dir()?.join("config.toml"))
}

/// `%APPDATA%\Lumen\restore.json` — every system change we have made.
pub fn restore_file() -> Result<PathBuf> {
    Ok(data_dir()?.join("restore.json"))
}

/// `%APPDATA%\Lumen\logs`
pub fn log_dir() -> Result<PathBuf> {
    let dir = data_dir()?.join("logs");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}
