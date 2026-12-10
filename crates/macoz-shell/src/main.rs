//! `macoz-shell` — the background process that owns global state.
//!
//! Phase 0: capability gate, config, logging, restore ledger, tray, panic hotkey.
//! Phase 1 (here): taskbar coexistence with an Explorer-restart watchdog, the window
//! registry, and the app inventory. The dock renderer is a separate process that will
//! consume these over IPC.
//!
//! Built as a console binary while Phase 1 is in progress so `--dump` is readable; it
//! becomes `#![windows_subsystem = "windows"]` when the dock ships.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod fullmode;
mod supervisor;
mod win32_source;

use anyhow::Result;
use macoz_core::restore::Change;
use macoz_core::{
    logging, paths, Config, RestoreLedger, ShellEvent, WindowRegistry, APP_NAME, VERSION,
};
use macoz_winapi::caps::MIN_SUPPORTED_BUILD;
use macoz_winapi::tray::{drain_events, pump_one, HostEvent, HostWindow, TrayIcon};
use macoz_winapi::{apps, dialog, dpi, hotkey, taskbar, window_list, Caps};
use tracing::{debug, error, info, warn};

use crate::win32_source::Win32Windows;

const WINDOW_CLASS: &str = macoz_core::ipc::SHELL_WINDOW_CLASS;
/// Ledger id for the taskbar's original auto-hide state.
const LEDGER_TASKBAR: &str = "taskbar.autohide";

fn main() -> Result<()> {
    // A release build has no console of its own; print to the one that started us, if any.
    macoz_winapi::console::attach_parent();
    // Before anything else, and before any window exists: an unaware process is lied to
    // about every coordinate it will ever read (`macoz_winapi::dpi`).
    let dpi_was_unset = dpi::enable_per_monitor_awareness();

    let _log_guard = logging::init("shell")?;
    debug!(
        dpi_awareness_set_here = dpi_was_unset,
        "per-monitor DPI awareness"
    );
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
        dialog::error("Macoz cannot run here", &message);
        std::process::exit(1);
    }

    if std::env::args().any(|arg| arg == "--dump") {
        return dump(&caps);
    }

    if caps.managed_device {
        warn!("managed device: Group Policy may refuse notification access or startup tasks");
    }

    let config = Config::load_or_create()?;
    info!(config_file = %paths::config_file()?.display(), "config loaded");

    // Windows' own Recycle Bin icon follows `general.macoz_icons` (recorded in the ledger).
    if let Err(err) = macoz_winapi::look::sync_icons(&config) {
        warn!(error = %err, "could not update the Recycle Bin icon");
    }

    let mut ledger = RestoreLedger::load()?;
    info!(
        recorded_changes = ledger.changes.len(),
        "restore ledger loaded"
    );

    let host = HostWindow::create(WINDOW_CLASS)?;
    // Full Shell Mode: Windows started us in place of Explorer (see `macoz-guard`). Provide the
    // taskbar window other programs look for, before any surface asks for screen space.
    let full_shell = std::env::args().any(|a| a == "--full-shell");
    let full = if full_shell { fullmode::start() } else { None };
    if full.is_some() {
        // Explorer painted the wallpaper; ask Windows to paint it on the bare desktop instead.
        macoz_winapi::look::broadcast();
    }
    if !full_shell {
        fullmode::clear_tray_file();
    }
    // The tray icon needs a taskbar to put it on. In Full Shell Mode our own taskbar window may
    // not accept it yet (or at all); the shell must still start, since there is nothing to fall
    // back to but a black screen, and Ctrl+Alt+Shift+L remains the way out.
    let tray = match TrayIcon::add(&host, &format!("{APP_NAME} {VERSION}")) {
        Ok(t) => t,
        Err(err) if full_shell => {
            warn!(error = %err, "no tray icon in Full Shell Mode");
            TrayIcon::detached(&host)
        }
        Err(err) => return Err(err),
    };

    match hotkey::register_panic(&host) {
        Ok(()) => info!("panic hotkey registered: Ctrl+Alt+Shift+L"),
        // Not fatal, but the user loses their escape hatch — say so loudly.
        Err(err) => warn!(error = %err, "panic hotkey unavailable"),
    }

    // Shell events before the taskbar is touched: if anything below fails, we have not
    // changed the user's system yet.
    let shell_hook = window_list::subscribe_to_shell_events(&host)?;
    let taskbar_created = taskbar::taskbar_created_message();
    macoz_winapi::tray::watch_messages(shell_hook, taskbar_created);
    // Don't rely on the tray icon's exemption: allow the broadcast explicitly (UIPI).
    macoz_winapi::handle::allow_message_from_lower_privilege(&host, taskbar_created);

    let windows = Win32Windows;
    let mut registry = WindowRegistry::seed(&windows);
    info!(windows = registry.len(), "window registry ready");

    // Macoz's look in Windows (theme, accent, cursors, sounds, wallpaper): only what the user
    // switched on, every change in the restore ledger. Re-checked once a minute so a
    // sunset schedule can flip it.
    if let Err(err) = macoz_winapi::look::sync(&config) {
        warn!(error = %err, "could not apply the Windows look");
    }
    sync_start_at_login(&config);
    host.set_timer(supervisor::LOOK_TIMER, 60_000);
    if !config.general.onboarded
        && macoz_core::paths::spawn_sibling("macoz-settings.exe", &["--onboarding"])
    {
        info!("first run: showing the walkthrough");
    }

    let mut dock =
        supervisor::Supervisor::new("dock", "macoz-dock.exe", macoz_core::ipc::DOCK_WINDOW_CLASS)?;
    let mut menubar = supervisor::Supervisor::new(
        "menu bar",
        "macoz-menubar.exe",
        macoz_core::ipc::MENUBAR_WINDOW_CLASS,
    )?;
    let mut panels = supervisor::Supervisor::new(
        "panels",
        "macoz-panels.exe",
        macoz_core::ipc::PANELS_WINDOW_CLASS,
    )?;
    let mut spotlight = supervisor::Supervisor::new(
        "search",
        "macoz-spotlight.exe",
        macoz_core::ipc::SPOTLIGHT_WINDOW_CLASS,
    )?;
    let mut windows_mgr = supervisor::Supervisor::new(
        "windows",
        "macoz-missioncontrol.exe",
        macoz_core::ipc::WINDOWS_WINDOW_CLASS,
    )?;
    if config.windows.enabled {
        windows_mgr.start();
        host.set_timer(
            supervisor::WINDOWS_CHECK_TIMER,
            supervisor::CHECK_INTERVAL_MS,
        );
    }
    // Full Shell Mode: nothing else paints the wallpaper or the desktop icons.
    let mut desktop = supervisor::Supervisor::new(
        "desktop",
        "macoz-desktop.exe",
        macoz_core::ipc::DESKTOP_WINDOW_CLASS,
    )?;
    if full.is_some() {
        // Explorer normally starts the Run keys and Startup folders at sign-in; now it is up to us. Wait a moment so
        // the taskbar window and the tray list are ready for programs that put an icon there.
        let _ = std::thread::Builder::new()
            .name("macoz-startup".into())
            .spawn(|| {
                std::thread::sleep(std::time::Duration::from_secs(3));
                macoz_winapi::startup::run_once_per_sign_in();
            });
        desktop.start();
        host.set_timer(
            supervisor::DESKTOP_CHECK_TIMER,
            supervisor::CHECK_INTERVAL_MS,
        );
    }
    if config.spotlight.enabled {
        spotlight.start();
        host.set_timer(
            supervisor::SPOTLIGHT_CHECK_TIMER,
            supervisor::CHECK_INTERVAL_MS,
        );
    }
    if config.panels.enabled {
        // With the Macoz package installed the panels start through it and get package
        // identity, which Windows requires for reading notifications.
        if let Some(family) = macoz_winapi::package::installed_family_name() {
            panels.use_package(macoz_winapi::package::panels_launch_target(&family));
        } else {
            info!("the Macoz package is not installed; panels run without notification access");
        }
        panels.start();
        host.set_timer(
            supervisor::PANELS_CHECK_TIMER,
            supervisor::CHECK_INTERVAL_MS,
        );
    }
    if config.dock.enabled {
        if !full_shell {
            apply_taskbar_autohide(&mut ledger)?;
        }
        dock.start();
        host.set_timer(supervisor::DOCK_CHECK_TIMER, supervisor::CHECK_INTERVAL_MS);
    }
    if config.menubar.enabled {
        menubar.start();
        host.set_timer(
            supervisor::MENUBAR_CHECK_TIMER,
            supervisor::CHECK_INTERVAL_MS,
        );
    }

    info!("shell ready");
    let mut shell = Shell {
        caps: &caps,
        tray: &tray,
        host: &host,
        windows: &windows,
        registry: &mut registry,
        ledger: &mut ledger,
        dock: &mut dock,
        menubar: &mut menubar,
        panels: &mut panels,
        spotlight: &mut spotlight,
        windows_mgr: &mut windows_mgr,
        desktop: &mut desktop,
        full: full.as_ref().map(|(_, s)| s.clone()),
        dock_enabled: config.dock.enabled,
    };
    if let Some((h, _)) = &full {
        h.broadcast_created();
    }
    shell.run();

    // Stop the surfaces before restoring: they must release their screen-edge reservations first.
    dock.stop();
    menubar.stop();
    panels.stop();
    spotlight.stop();
    windows_mgr.stop();
    desktop.stop();
    hotkey::unregister_panic(&host);
    restore_windows_state()?;
    info!("exited cleanly");
    Ok(())
}

/// Auto-hide the Windows taskbar, recording the user's original state **first** so it
/// survives a crash between the two (`knowledge.md` §11.2).
fn apply_taskbar_autohide(ledger: &mut RestoreLedger) -> Result<()> {
    let previous = taskbar::state();
    ledger.record(
        LEDGER_TASKBAR,
        Change::TaskbarAutoHide {
            previous: previous.autohide,
        },
    )?;

    match taskbar::hide() {
        Ok(_) => {
            info!(was_autohide = previous.autohide, "taskbar set to auto-hide");
            Ok(())
        }
        Err(err) => {
            // Nothing changed, so do not leave a restore entry claiming otherwise.
            warn!(error = %err, "could not auto-hide the taskbar");
            ledger.forget(LEDGER_TASKBAR)?;
            Ok(())
        }
    }
}

/// Everything the message loop needs, bundled so the loop reads as behaviour rather
/// than as a parameter list.
struct Shell<'a> {
    caps: &'a Caps,
    tray: &'a TrayIcon,
    host: &'a HostWindow,
    windows: &'a Win32Windows,
    registry: &'a mut WindowRegistry,
    ledger: &'a mut RestoreLedger,
    dock: &'a mut supervisor::Supervisor,
    menubar: &'a mut supervisor::Supervisor,
    panels: &'a mut supervisor::Supervisor,
    spotlight: &'a mut supervisor::Supervisor,
    windows_mgr: &'a mut supervisor::Supervisor,
    desktop: &'a mut supervisor::Supervisor,
    full: Option<fullmode::Shared>,
    dock_enabled: bool,
}

impl Shell<'_> {
    fn run(&mut self) {
        while pump_one() {
            for event in drain_events() {
                match event {
                    HostEvent::ShellHook { code, handle } => {
                        let change = self
                            .registry
                            .apply(self.windows, ShellEvent::decode(code, handle));
                        debug!(
                            ?change,
                            windows = self.registry.len(),
                            "window registry updated"
                        );
                    }
                    HostEvent::TaskbarCreated => self.on_explorer_restart(),
                    HostEvent::Timer(supervisor::DOCK_CHECK_TIMER) => self.dock.check(),
                    HostEvent::Timer(supervisor::MENUBAR_CHECK_TIMER) => self.menubar.check(),
                    HostEvent::Timer(supervisor::PANELS_CHECK_TIMER) => self.panels.check(),
                    HostEvent::Timer(supervisor::SPOTLIGHT_CHECK_TIMER) => self.spotlight.check(),
                    HostEvent::Timer(supervisor::WINDOWS_CHECK_TIMER) => self.windows_mgr.check(),
                    HostEvent::Timer(supervisor::DESKTOP_CHECK_TIMER) => self.desktop.check(),
                    HostEvent::Timer(supervisor::LOOK_TIMER) => {
                        // Read the file again: the settings app edits it while we run.
                        if let Ok(config) = Config::load_or_create() {
                            if let Err(err) = macoz_winapi::look::sync(&config) {
                                warn!(error = %err, "could not apply the Windows look");
                            }
                            sync_start_at_login(&config);
                        }
                        if let Some(f) = &self.full {
                            fullmode::prune(f);
                        }
                    }
                    HostEvent::TrayClick { index, button } => {
                        if let Some(f) = &self.full {
                            fullmode::click(f, index, button);
                        }
                    }
                    HostEvent::Timer(_) => {}
                    HostEvent::About => self.show_about(),
                    HostEvent::Quit => {
                        info!("quit requested from the tray");
                        return;
                    }
                    HostEvent::RestoreAndQuit => {
                        info!("restore-and-quit requested");
                        self.dock.stop();
                        self.menubar.stop();
                        self.panels.stop();
                        self.spotlight.stop();
                        self.windows_mgr.stop();
                        self.desktop.stop();
                        if let Err(err) = restore_windows_state() {
                            error!(error = %err, "restore failed");
                        }
                        return;
                    }
                }
            }
        }
    }

    fn show_about(&self) {
        dialog::info(
            &format!("{APP_NAME} {VERSION}"),
            &format!(
                "{APP_NAME} {VERSION}\n\n{}\n\nOpen windows: {}\nFocused: {}\n\n\
                 Panic hotkey: Ctrl+Alt+Shift+L",
                self.caps.summary(),
                self.registry.len(),
                self.registry
                    .focused()
                    .map(|w| w.title.as_str())
                    .unwrap_or("desktop")
            ),
        );
    }

    /// Explorer restarting throws away our tray icon and every taskbar tweak, and tells us
    /// only through `TaskbarCreated`. Put it all back.
    ///
    /// The shell-hook registration itself survives the restart, but events can be missed
    /// while Explorer is down, so the registry is always rebuilt from enumeration.
    fn on_explorer_restart(&mut self) {
        if self.full.is_some() {
            // Full Shell Mode: `TaskbarCreated` is our own taskbar window announcing itself. There is no Explorer
            // and no Windows taskbar to put back, only the window list to rebuild.
            info!("taskbar window announced itself; refreshing the window list");
            self.registry.resync(self.windows);
            return;
        }
        warn!("Explorer restarted; re-applying shell state");

        if let Err(err) = self.tray.refresh() {
            error!(error = %err, "could not restore the tray icon");
        }
        if let Err(err) = window_list::resubscribe_to_shell_events(self.host) {
            error!(error = %err, "could not re-subscribe to shell events");
        }
        self.registry.resync(self.windows);
        if self.dock_enabled {
            // The original state is already recorded; re-applying must not overwrite it,
            // which `record` guarantees by keeping the first value for an id.
            if let Err(err) = apply_taskbar_autohide(self.ledger) {
                error!(error = %err, "could not re-apply taskbar auto-hide");
            }
        }
    }
}

/// Keep "start when I sign in" in step with the setting. Only for an installed Macoz: a copy run
/// from a build folder must not register itself to start at sign-in.
fn sync_start_at_login(config: &Config) {
    if let Some(dir) = macoz_winapi::install::installed_dir() {
        if let Err(err) = macoz_winapi::install::set_start_at_login(
            config.general.start_at_login,
            &dir.join("macoz-shell.exe"),
        ) {
            warn!(error = %err, "could not update start at sign-in");
        }
    }
}

/// Put every system change back. Safe to call twice.
fn restore_windows_state() -> Result<()> {
    let mut ledger = RestoreLedger::load()?;
    if ledger.is_empty() {
        info!("no system changes to restore");
        return Ok(());
    }

    if let Some(Change::TaskbarAutoHide { previous }) = ledger.get(LEDGER_TASKBAR).cloned() {
        let target = taskbar::TaskbarState { autohide: previous };
        match taskbar::restore(target) {
            Ok(()) => {
                info!(autohide = previous, "taskbar restored");
                ledger.forget(LEDGER_TASKBAR)?;
            }
            Err(err) => error!(error = %err, "could not restore the taskbar"),
        }
    }

    // Macoz's look goes with Macoz: theme, accent, cursors, sounds and wallpaper return to what
    // they were. (The next start applies them again if they are still switched on.)
    match macoz_winapi::look::revert_all(&mut ledger) {
        Ok(0) => {}
        Ok(n) => info!(settings = n, "Windows look restored"),
        Err(err) => error!(error = %err, "could not restore the Windows look"),
    }

    if !ledger.is_empty() {
        warn!(
            changes = ledger.changes.len(),
            "some changes are not revertible by this build yet; run macoz-restore.exe"
        );
    }
    Ok(())
}

/// `--dump`: print what Macoz can see and exit. Changes nothing outside Macoz's own
/// cache directory. The first thing to run on a new Windows machine, and the fastest way
/// to tell a capability problem from a bug.
fn dump(caps: &Caps) -> Result<()> {
    println!("{APP_NAME} {VERSION}");
    println!("{}\n", caps.summary());

    let state = taskbar::state();
    println!(
        "taskbar: present={} autohide={} saved_autohide={} rect={:?}\n",
        taskbar::exists(),
        state.autohide,
        taskbar::saved_autohide()
            .map(|b| b.to_string())
            .unwrap_or_else(|| "unknown".into()),
        taskbar::rect()
    );

    // Go through the registry rather than the raw list, so `--dump` exercises the same
    // filtering the dock will see.
    let registry = WindowRegistry::seed(&Win32Windows);
    if registry.is_empty() {
        println!("open windows: none");
    } else {
        println!("open windows: {}", registry.len());
    }
    // COM first: reading a window's AppUserModelID goes through its property store.
    let _com = apps::ComApartment::enter()?;
    for window in registry.windows().take(40) {
        let exe = window.executable_name().unwrap_or("<unreadable>");
        let state = if window.minimized {
            "minimized"
        } else {
            "visible"
        };
        let aumid = window_list::app_user_model_id(window.id).unwrap_or_else(|| "-".into());
        println!("  [{exe}] {state}: {}  (aumid={aumid})", window.title);
    }

    let installed = apps::list()?;
    println!("\ninstalled apps: {}", installed.len());
    for app in installed.iter().take(40) {
        let target = app.target_path.as_deref().unwrap_or("-");
        println!("  {} - {}  (target={target})", app.display_name, app.aumid);
    }
    if installed.len() > 40 {
        println!("  ... and {} more", installed.len() - 40);
    }

    // The dock's row, built by the same code the dock uses, from the same inputs.
    let records: Vec<macoz_core::dock::AppRecord> = installed
        .iter()
        .map(|a| macoz_core::dock::AppRecord {
            app_id: a.aumid.clone(),
            display_name: a.display_name.clone(),
            target_path: a.target_path.clone(),
        })
        .collect();
    let windows: Vec<macoz_core::dock::WindowRecord> = registry
        .windows()
        .map(|w| macoz_core::dock::WindowRecord {
            id: w.id,
            aumid: window_list::app_user_model_id(w.id),
            executable: w.executable.clone(),
            title: w.title.clone(),
            minimized: w.minimized,
        })
        .collect();
    let pins = Config::load_or_create()
        .map(|c| c.dock.pinned)
        .unwrap_or_default();
    let taskbar_pins = macoz_winapi::taskbar::pinned_apps_blob()
        .map(|blob| macoz_core::pins::pins_from_taskband(&blob, &records))
        .unwrap_or_default();
    println!("\nwindows taskbar pins that would be imported: {taskbar_pins:?}");
    let status = macoz_winapi::status::read_all();
    println!("menu bar status readings: {status:?}");
    let model = macoz_core::dock::build_model(&pins, &records, &windows).with_trash();
    println!("\ndock model ({} items):", model.items.len());
    for (i, item) in model.items.iter().enumerate() {
        if model.separators.contains(&i) {
            println!("  ----");
        }
        println!(
            "  {}{} windows={} key={:?}",
            if item.pinned { "[pinned] " } else { "" },
            item.label,
            item.windows.len(),
            item.key
        );
    }

    // Icons are the part most likely to be quietly wrong, so prove extraction works on
    // real apps rather than claiming it does. Nothing is written to the cache here.
    let mut icons = macoz_winapi::icons::IconService::open()?;
    println!(
        "\nicon extraction (cache holds {} entries):",
        icons.entry_count()
    );
    // Sample every app-ID shape, not just the first few in sort order: package AUMIDs
    // (`pkg!App`), auto-generated ones, and known-folder paths (`{GUID}\path.exe`). The
    // path shape is the one that broke on the first real Windows run.
    let mut sample: Vec<&apps::AppEntry> = installed.iter().take(3).collect();
    let package = installed.iter().find(|a| a.aumid.contains('!'));
    let path_based = installed
        .iter()
        .find(|a| macoz_core::app_id::is_path_based(&a.aumid));
    for extra in [package, path_based].into_iter().flatten() {
        if !sample.iter().any(|a| a.aumid == extra.aumid) {
            sample.push(extra);
        }
    }
    for app in sample {
        match icons.app(&app.aumid, 96, false) {
            Ok(icon) => println!(
                "  {}x{} ({} KiB) - {}",
                icon.width,
                icon.height,
                icon.rgba.len() / 1024,
                app.display_name
            ),
            Err(err) => println!("  failed - {}: {err}", app.display_name),
        }
    }
    let (hits, misses) = icons.stats();
    println!("  cache: {hits} hit(s), {misses} extraction(s)");
    Ok(())
}

/// A panic must never leave the user without a taskbar (`knowledge.md` §11.4).
fn install_panic_hook() {
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        error!(panic = %info, "PANIC in macoz-shell");
        if let Err(err) = restore_windows_state() {
            error!(error = %err, "restore during panic failed");
        }
        default_hook(info);
    }));
}
