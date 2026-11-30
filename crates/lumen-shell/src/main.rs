//! `lumen-shell` — the background process that owns global state.
//!
//! Phase 0 scope: capability gate, config, logging, the restore ledger, a tray icon and
//! the panic hotkey. Phases 1+ add the window registry, app inventory, shell hooks,
//! virtual desktops, IPC and surface supervision (`plan.md`).
//!
//! Built as a console binary for now so Phase 0 debugging is easy; it becomes
//! `#![windows_subsystem = "windows"]` the moment the dock ships.

#![forbid(unsafe_code)]

use anyhow::Result;
use lumen_core::{logging, paths, Config, RestoreLedger, APP_NAME, VERSION};
use lumen_winapi::caps::MIN_SUPPORTED_BUILD;
use lumen_winapi::tray::{drain_events, pump_one, HostWindow, TrayEvent, TrayIcon};
use lumen_winapi::{dialog, hotkey, Caps};
use tracing::{error, info, warn};

const WINDOW_CLASS: &str = "LumenShellHost";

fn main() -> Result<()> {
    let _log_guard = logging::init("shell")?;
    install_panic_hook();

    let caps = Caps::detect();
    if !caps.supported {
        let message = format!(
            "{APP_NAME} needs Windows 11 (build {MIN_SUPPORTED_BUILD} or newer).\n\n\
             This machine reports: {}\n\n\
             Nothing has been changed on your system.",
            caps.summary()
        );
        error!(build = caps.build, "unsupported Windows build, exiting");
        dialog::error("Lumen cannot run here", &message);
        std::process::exit(1);
    }

    if caps.managed_device {
        warn!("managed device: Group Policy may refuse notification access or startup tasks");
    }
    if !caps.webview2 {
        warn!("WebView2 runtime not found; panel surfaces will not start until it is installed");
    }

    let config = Config::load_or_create()?;
    info!(config_file = %paths::config_file()?.display(), "config loaded");

    let ledger = RestoreLedger::load()?;
    info!(
        recorded_changes = ledger.changes.len(),
        "restore ledger loaded"
    );

    let host = HostWindow::create(WINDOW_CLASS)?;
    let _tray = TrayIcon::add(&host, &format!("{APP_NAME} {VERSION}"))?;

    if let Err(err) = hotkey::register_panic(&host) {
        // Not fatal, but the user loses their escape hatch — say so loudly.
        warn!(error = %err, "panic hotkey unavailable");
    } else {
        info!("panic hotkey registered: Ctrl+Alt+Shift+L");
    }

    info!(dock_enabled = config.dock.enabled, "shell ready");
    run_message_loop(&caps);

    hotkey::unregister_panic(&host);
    restore_windows_state()?;
    info!("exited cleanly");
    Ok(())
}

fn run_message_loop(caps: &Caps) {
    while pump_one() {
        for event in drain_events() {
            match event {
                TrayEvent::About => {
                    dialog::info(
                        &format!("{APP_NAME} {VERSION}"),
                        &format!(
                            "{APP_NAME} {VERSION}\n\n{}\n\nPanic hotkey: Ctrl+Alt+Shift+L",
                            caps.summary()
                        ),
                    );
                }
                TrayEvent::Quit => {
                    info!("quit requested from the tray");
                    return;
                }
                TrayEvent::RestoreAndQuit => {
                    info!("restore-and-quit requested");
                    if let Err(err) = restore_windows_state() {
                        error!(error = %err, "restore failed");
                    }
                    return;
                }
            }
        }
    }
}

/// Put every system change back. Phase 0 changes nothing, so this only reports — but the
/// call site exists from day one so no later phase can forget it.
fn restore_windows_state() -> Result<()> {
    let ledger = RestoreLedger::load()?;
    if ledger.is_empty() {
        info!("no system changes to restore");
        return Ok(());
    }
    // TODO(Phase 1): replay `Change::TaskbarAutoHide` and `Change::RegistryValue`.
    warn!(
        changes = ledger.changes.len(),
        "restore not implemented yet for these changes; run lumen-restore.exe"
    );
    Ok(())
}

/// A panic must never leave the user without a taskbar (`knowledge.md` §11.4).
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        error!(panic = %info, "PANIC in lumen-shell");
        if let Err(err) = restore_windows_state() {
            error!(error = %err, "restore during panic failed");
        }
        default_hook(info);
    }));
}
