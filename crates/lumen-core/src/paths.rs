//! Where Lumen keeps its things. Everything is per-user; nothing is written to
//! `Program Files` at runtime.

use std::path::PathBuf;

use anyhow::{Context, Result};
use directories::ProjectDirs;

fn project_dirs() -> Result<ProjectDirs> {
    ProjectDirs::from("dev", "Lumen", crate::APP_NAME)
        .context("could not resolve the per-user application data directory")
}

/// `%APPDATA%\Lumen`
pub fn data_dir() -> Result<PathBuf> {
    let dir = project_dirs()?.data_dir().to_path_buf();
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
