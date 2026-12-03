//! What installing Lumen puts on a PC, and how it comes off again (`plan.md` Phase 7).
//!
//! Everything is per-user: files in `%LOCALAPPDATA%\Programs\Lumen`, four small things in
//! `HKEY_CURRENT_USER` (the Apps & features entry, the install marker, the start-at-sign-in entry)
//! and one Start menu shortcut. No machine-wide keys, no services, no administrator rights.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use lumen_core::restore::RegData;

use crate::registry;

const UNINSTALL_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Uninstall\Lumen";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const MARKER_KEY: &str = r"Software\Lumen";

/// `%LOCALAPPDATA%\Programs\Lumen`.
pub fn default_dir() -> Result<PathBuf> {
    let base = std::env::var_os("LOCALAPPDATA").context("LOCALAPPDATA is not set")?;
    Ok(PathBuf::from(base).join("Programs").join("Lumen"))
}

/// Where Lumen is installed, if the installer put it there.
pub fn installed_dir() -> Option<PathBuf> {
    match registry::read_typed(MARKER_KEY, "InstallDir")? {
        RegData::Text(t) if !t.is_empty() => Some(PathBuf::from(t)),
        _ => None,
    }
}

fn start_menu_link() -> Result<PathBuf> {
    let base = std::env::var_os("APPDATA").context("APPDATA is not set")?;
    Ok(PathBuf::from(base).join(r"Microsoft\Windows\Start Menu\Programs\Lumen.lnk"))
}

/// Write the install marker, the Apps & features entry and the Start menu shortcut.
pub fn register(dir: &Path, version: &str, size_kb: u32) -> Result<()> {
    let text = |s: &str| RegData::Text(s.to_string());
    let setup = dir.join("lumen-setup.exe");
    let uninstall = format!("\"{}\" --uninstall", setup.display());
    registry::write_typed(MARKER_KEY, "InstallDir", &text(&dir.to_string_lossy()))?;
    registry::write_typed(MARKER_KEY, "Version", &text(version))?;
    for (name, data) in [
        ("DisplayName", text("Lumen")),
        ("DisplayVersion", text(version)),
        ("Publisher", text("Lumen")),
        ("InstallLocation", text(&dir.to_string_lossy())),
        (
            "DisplayIcon",
            text(&dir.join("lumen-shell.exe").to_string_lossy()),
        ),
        ("UninstallString", text(&uninstall)),
        (
            "QuietUninstallString",
            text(&format!("{uninstall} --silent")),
        ),
        ("NoModify", RegData::Dword(1)),
        ("NoRepair", RegData::Dword(1)),
        ("EstimatedSize", RegData::Dword(size_kb)),
    ] {
        registry::write_typed(UNINSTALL_KEY, name, &data)?;
    }
    let link = start_menu_link()?;
    if let Some(parent) = link.parent() {
        std::fs::create_dir_all(parent)?;
    }
    shortcut(&link, &dir.join("lumen-shell.exe"), "Lumen")?;
    Ok(())
}

/// Take back everything [`register`] and [`set_start_at_login`] wrote.
pub fn unregister() -> Result<()> {
    registry::delete_value(RUN_KEY, "Lumen")?;
    registry::delete_key_tree(UNINSTALL_KEY)?;
    registry::delete_key_tree(MARKER_KEY)?;
    if let Ok(link) = start_menu_link() {
        let _ = std::fs::remove_file(link);
    }
    Ok(())
}

/// Start Lumen when the person signs in (or stop doing so).
pub fn set_start_at_login(on: bool, exe: &Path) -> Result<()> {
    if on {
        let value = RegData::Text(format!("\"{}\"", exe.display()));
        if registry::read_typed(RUN_KEY, "Lumen").as_ref() != Some(&value) {
            registry::write_typed(RUN_KEY, "Lumen", &value)?;
        }
        Ok(())
    } else {
        registry::delete_value(RUN_KEY, "Lumen")
    }
}

/// Make a `.lnk` file.
fn shortcut(link: &Path, target: &Path, description: &str) -> Result<()> {
    use windows::core::{Interface, HSTRING};
    use windows::Win32::System::Com::{CoCreateInstance, IPersistFile, CLSCTX_INPROC_SERVER};
    use windows::Win32::UI::Shell::{IShellLinkW, ShellLink};
    // SAFETY: standard COM use on the caller's apartment; every string outlives its call.
    unsafe {
        let sl: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)
            .context("creating a shortcut")?;
        sl.SetPath(&HSTRING::from(target.as_os_str()))?;
        sl.SetDescription(&HSTRING::from(description))?;
        if let Some(dir) = target.parent() {
            sl.SetWorkingDirectory(&HSTRING::from(dir.as_os_str()))?;
        }
        let file: IPersistFile = sl.cast()?;
        file.Save(&HSTRING::from(link.as_os_str()), true)?;
    }
    Ok(())
}
