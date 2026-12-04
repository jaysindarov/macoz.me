//! `lumen-setup` — install and uninstall Lumen (`plan.md` Phase 7).
//!
//! One `.exe`: the release build appends the program files to it (`lumen-pack setup`). Run with no
//! arguments it installs for the current user (no administrator rights, nothing machine-wide);
//! `--uninstall` stops Lumen, runs the restore tool so Windows is exactly as it was, and removes
//! everything it put there. `--silent` asks nothing; `--purge` also deletes Lumen's settings.

#![forbid(unsafe_code)]

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use lumen_core::{bundle, i18n, logging};
use lumen_winapi::apps::ComApartment;
use lumen_winapi::{dialog, install, window_list};
use tracing::{info, warn};

fn main() -> Result<()> {
    let _log = logging::init("setup").ok();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    let _com = ComApartment::enter()?;
    let lang = i18n::Lang::pick("auto", &lumen_winapi::look::locale_name());
    let result = if has("--uninstall") {
        uninstall(has("--silent"), has("--purge"), lang)
    } else {
        install_now(has("--silent"), has("--no-launch"), lang)
    };
    if let Err(err) = &result {
        warn!(error = %err, "setup failed");
        if !has("--silent") {
            dialog::error(
                "Lumen setup",
                &format!("{err:#}\n\nNothing else was changed."),
            );
        }
    }
    result
}

fn running_lumen() -> bool {
    window_list::window_exists(lumen_core::ipc::SHELL_WINDOW_CLASS)
}

/// Ask Lumen to quit and wait; kill what is left.
fn stop_lumen() {
    lumen_winapi::tray::request_quit();
    let until = Instant::now() + Duration::from_secs(8);
    while Instant::now() < until && running_lumen() {
        std::thread::sleep(Duration::from_millis(250));
    }
    std::thread::sleep(Duration::from_millis(500));
    for name in [
        "lumen-shell",
        "lumen-dock",
        "lumen-menubar",
        "lumen-panels",
        "lumen-spotlight",
        "lumen-missioncontrol",
        "lumen-settings",
        // `lumen-guard` is deliberately not here: while it is the registered shell, killing it ends the sign-in
        // session. The uninstaller removes the shell registration instead (see `lumen-guard --disable`).
        "lumen-desktop",
    ] {
        let _ = hidden("taskkill")
            .args(["/f", "/im", &format!("{name}.exe")])
            .output();
    }
}

fn hidden(program: &str) -> std::process::Command {
    use std::os::windows::process::CommandExt;
    let mut c = std::process::Command::new(program);
    c.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    c
}

fn install_now(silent: bool, no_launch: bool, _lang: i18n::Lang) -> Result<()> {
    let me = std::env::current_exe().context("finding the installer")?;
    let exe = std::fs::read(&me).context("reading the installer")?;
    let Some(payload) = bundle::find(&exe) else {
        bail!("this installer has no program files inside it (it was not built with lumen-pack)");
    };
    let files = bundle::unpack(payload)?;
    if !files.iter().any(|(n, _)| n == "lumen-shell.exe") {
        bail!("the installer payload has no lumen-shell.exe");
    }
    let dir = install::default_dir()?;
    info!(dir = %dir.display(), files = files.len(), "installing");

    if running_lumen() {
        stop_lumen();
    }
    // Keep the version being replaced, so one step back is always possible.
    let previous = dir.with_file_name("Lumen.previous");
    if dir.join("lumen-shell.exe").exists() {
        let _ = std::fs::remove_dir_all(&previous);
        std::fs::rename(&dir, &previous).context("moving the old version aside")?;
    }
    std::fs::create_dir_all(&dir).context("creating the install folder")?;
    let mut total = 0u64;
    for (name, data) in &files {
        let to = dir.join(name);
        if let Some(parent) = to.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&to, data).with_context(|| format!("writing {}", to.display()))?;
        total += data.len() as u64;
    }
    // The uninstaller is this very program.
    std::fs::copy(&me, dir.join("lumen-setup.exe")).context("copying the uninstaller")?;
    install::register(&dir, lumen_core::VERSION, (total / 1024) as u32 + 1)?;
    let config = lumen_core::Config::load_or_create()?;
    install::set_start_at_login(config.general.start_at_login, &dir.join("lumen-shell.exe"))?;

    if !no_launch {
        std::process::Command::new(dir.join("lumen-shell.exe"))
            .current_dir(&dir)
            .spawn()
            .context("starting Lumen")?;
    }
    if !silent {
        dialog::info(
            "Lumen",
            "Lumen is installed.\n\nIt starts when you sign in. To quit and get Windows back at any time press Ctrl+Alt+Shift+L, or uninstall it from Settings > Apps.",
        );
    }
    Ok(())
}

fn uninstall(silent: bool, purge: bool, _lang: i18n::Lang) -> Result<()> {
    let dir = install::installed_dir()
        .or_else(|| install::default_dir().ok())
        .context("Lumen does not seem to be installed")?;
    if !silent
        && !dialog::confirm(
            "Uninstall Lumen",
            "Remove Lumen and put Windows back exactly as it was?",
        )
    {
        return Ok(());
    }
    stop_lumen();
    // Windows first: the restore tool undoes theme, accent, cursors, sounds, wallpaper and the taskbar.
    let restore = dir.join("lumen-restore.exe");
    if restore.exists() {
        let status = std::process::Command::new(&restore).arg("--quiet").status();
        info!(?status, "restore tool finished");
    }
    let purge = purge
        || (!silent
            && dialog::confirm(
                "Uninstall Lumen",
                "Also delete your Lumen settings and logs?",
            ));
    install::unregister()?;
    if purge {
        if let Ok(data) = lumen_core::paths::data_dir() {
            let _ = std::fs::remove_dir_all(data);
        }
    }
    remove_install_dir(&dir);
    if !silent {
        dialog::info("Lumen", "Lumen has been removed.");
    }
    Ok(())
}

/// Delete the install folder, including this running program, a moment after we exit.
fn remove_install_dir(dir: &Path) {
    let previous: PathBuf = dir.with_file_name("Lumen.previous");
    let _ = std::fs::remove_dir_all(&previous);
    // Everything but ourselves goes now.
    let me = std::env::current_exe().ok();
    if let Ok(read) = std::fs::read_dir(dir) {
        for e in read.flatten() {
            if Some(e.path()) == me {
                continue;
            }
            let _ = if e.path().is_dir() {
                std::fs::remove_dir_all(e.path())
            } else {
                std::fs::remove_file(e.path())
            };
        }
    }
    // Then a detached shell removes the folder once we have exited.
    let cmd = format!(
        "ping -n 3 127.0.0.1 >nul & rmdir /s /q \"{}\"",
        dir.display()
    );
    // `raw_arg`: cmd.exe parses its own command line, and Rust's quoting would mangle the quotes.
    use std::os::windows::process::CommandExt;
    let _ = hidden("cmd").arg("/C").raw_arg(cmd).spawn();
}
