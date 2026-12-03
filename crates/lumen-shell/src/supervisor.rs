//! Starting, watching and stopping a surface process: the dock and the menu bar
//! (`knowledge.md` #3, #25, #32).
//!
//! Each surface runs as its own process so a crash in its renderer cannot take the shell, the
//! tray and the restore path down with it. The shell starts it, restarts it after a crash
//! (up to a limit, so a dock that crashes on start does not spin), and stops it politely:
//! a surface owns an appbar reservation that only it can release, and a hard kill would leave
//! that strip of the screen reserved.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use lumen_winapi::window_list;
use tracing::{error, info, warn};

/// Host-window timer ids used to check on each surface.
pub const DOCK_CHECK_TIMER: usize = 7;
pub const MENUBAR_CHECK_TIMER: usize = 8;
pub const PANELS_CHECK_TIMER: usize = 9;
pub const SPOTLIGHT_CHECK_TIMER: usize = 10;
pub const WINDOWS_CHECK_TIMER: usize = 11;
/// Re-evaluates dark/light (sunrise-sunset) and the Windows look once a minute.
pub const LOOK_TIMER: usize = 12;
pub const DESKTOP_CHECK_TIMER: usize = 13;
/// How often to check, in milliseconds.
pub const CHECK_INTERVAL_MS: u32 = 2_000;

const MAX_CRASHES: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(60);
const POLITE_STOP_TIMEOUT: Duration = Duration::from_secs(3);

pub struct Supervisor {
    /// "dock", "menu bar": for the log.
    name: &'static str,
    window_class: &'static str,
    exe: PathBuf,
    child: Option<Child>,
    crashes: VecDeque<Instant>,
    gave_up: bool,
    /// Start through this package (shell address) instead of spawning the exe, so the process
    /// has package identity. Liveness is then the surface's window.
    packaged_target: Option<String>,
    packaged_started: Option<Instant>,
}

impl Supervisor {
    /// The surface's binary sits next to the shell's own executable.
    pub fn new(name: &'static str, exe_name: &str, window_class: &'static str) -> Result<Self> {
        let exe = std::env::current_exe()
            .context("locating lumen-shell.exe")?
            .with_file_name(exe_name);
        Ok(Self {
            name,
            window_class,
            exe,
            child: None,
            crashes: VecDeque::new(),
            gave_up: false,
            packaged_target: None,
            packaged_started: None,
        })
    }

    /// Run this surface through an installed package (`apps::shell_open_detached` address).
    pub fn use_package(&mut self, target: String) {
        self.packaged_target = Some(target);
    }

    fn window_exists(&self) -> bool {
        window_list::window_exists(self.window_class)
    }

    pub fn start(&mut self) {
        // A surface left behind by an earlier shell that crashed would hold its screen edge and
        // be unmanaged. Close it first, so there is only ever one.
        if window_list::request_close(self.window_class) {
            warn!(
                surface = self.name,
                "found one from an earlier run; asked it to close"
            );
            std::thread::sleep(Duration::from_millis(800));
        }
        if let Some(target) = self.packaged_target.clone() {
            info!(surface = self.name, %target, "starting through its package");
            lumen_winapi::apps::shell_open_detached(format!("shell:AppsFolder\\{target}"));
            self.packaged_started = Some(Instant::now());
            return;
        }
        if !self.exe.exists() {
            error!(surface = self.name, path = %self.exe.display(), "binary not found next to lumen-shell.exe");
            self.gave_up = true;
            return;
        }
        match Command::new(&self.exe).spawn() {
            Ok(child) => {
                info!(pid = child.id(), surface = self.name, "started");
                self.child = Some(child);
            }
            Err(err) => error!(surface = self.name, error = %err, "could not start it"),
        }
    }

    /// Called from the host timer. Restarts the surface if it exited.
    pub fn check(&mut self) {
        if self.gave_up {
            return;
        }
        if self.packaged_target.is_some() {
            // Packaged: alive while its window exists (after a grace period to start up).
            let starting = self
                .packaged_started
                .is_some_and(|t| t.elapsed() < Duration::from_secs(15));
            if self.packaged_started.is_none() || starting || self.window_exists() {
                return;
            }
            self.packaged_started = None;
            return self.note_crash_and_restart(None);
        }
        let exited = match self.child.as_mut().map(Child::try_wait) {
            Some(Ok(Some(status))) => Some(status),
            Some(Ok(None)) | None => None,
            Some(Err(err)) => {
                warn!(surface = self.name, error = %err, "could not query the process");
                None
            }
        };
        let Some(status) = exited else { return };
        self.child = None;
        self.note_crash_and_restart(Some(status.to_string()));
    }

    fn note_crash_and_restart(&mut self, status: Option<String>) {
        let now = Instant::now();
        self.crashes.push_back(now);
        while self
            .crashes
            .front()
            .is_some_and(|t| now - *t > CRASH_WINDOW)
        {
            self.crashes.pop_front();
        }
        if self.crashes.len() >= MAX_CRASHES {
            error!(
                surface = self.name,
                crashes = self.crashes.len(),
                "it keeps exiting; not restarting it again (see its log)"
            );
            self.gave_up = true;
            return;
        }
        warn!(
            ?status,
            surface = self.name,
            "exited unexpectedly; restarting it"
        );
        self.start();
    }

    /// Ask the surface to close and wait for it, so it releases its screen-edge reservation.
    /// Kills it only if it does not answer. Safe to call twice.
    pub fn stop(&mut self) {
        if self.packaged_target.is_some() {
            self.packaged_started = None;
            window_list::request_close(self.window_class);
            let deadline = Instant::now() + POLITE_STOP_TIMEOUT;
            while Instant::now() < deadline && self.window_exists() {
                std::thread::sleep(Duration::from_millis(100));
            }
            info!(surface = self.name, "stopped (packaged)");
            return;
        }
        let Some(mut child) = self.child.take() else {
            return;
        };
        window_list::request_close(self.window_class);
        let deadline = Instant::now() + POLITE_STOP_TIMEOUT;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                info!(surface = self.name, "stopped");
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        warn!(surface = self.name, "did not close in time; killing it (its screen-edge reservation may linger until Explorer restarts)");
        let _ = child.kill();
        let _ = child.wait();
    }
}
