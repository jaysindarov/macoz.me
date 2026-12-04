//! Where Macoz keeps its things. Everything is per-user; nothing is written to
//! `Program Files` at runtime.

use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::BaseDirs;

/// `%APPDATA%\Macoz` on Windows (`~/Library/Application Support/Macoz` when the host tests run
/// on macOS).
///
/// Deliberately not `directories::ProjectDirs`: on Windows that nests as
/// `%APPDATA%\<org>\<app>\data`, which put everything in `%APPDATA%\Macoz\Macoz\data` while
/// every document, and `macoz-restore`'s instructions, pointed at `%APPDATA%\Macoz`. Found on
/// the first real Windows run.
pub fn data_dir() -> Result<PathBuf> {
    let dir = BaseDirs::new()
        .context("could not resolve the per-user application data directory")?
        .data_dir()
        .join(crate::APP_NAME);
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}

/// `%APPDATA%\Macoz\config.toml` — the single config file, hot-reloaded.
/// A Macoz program next to the running one (`macoz-settings.exe`), if it is there.
pub fn sibling_exe(name: &str) -> Option<PathBuf> {
    let dir = std::env::current_exe().ok()?.parent()?.to_path_buf();
    let p = dir.join(name);
    p.is_file().then_some(p)
}

/// Start a program next to this one, detached. Returns false when it is missing or fails.
pub fn spawn_sibling(name: &str, args: &[&str]) -> bool {
    match sibling_exe(name) {
        Some(p) => std::process::Command::new(p).args(args).spawn().is_ok(),
        None => false,
    }
}

pub fn config_file() -> Result<PathBuf> {
    Ok(data_dir()?.join("config.toml"))
}

/// `%APPDATA%\Macoz\restore.json` — every system change we have made.
pub fn restore_file() -> Result<PathBuf> {
    Ok(data_dir()?.join("restore.json"))
}

/// `%APPDATA%\Macoz\logs`
pub fn log_dir() -> Result<PathBuf> {
    let dir = data_dir()?.join("logs");
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    Ok(dir)
}
