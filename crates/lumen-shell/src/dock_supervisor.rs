//! Starting, watching and stopping the dock process (`knowledge.md` #3, #25).
//!
//! The dock runs as its own process so a crash in its renderer cannot take the shell, the
//! tray and the restore path down with it. The shell starts it, restarts it after a crash
//! (up to a limit, so a dock that crashes on start does not spin), and stops it politely:
//! the dock owns an appbar reservation that only it can release, and a hard kill would leave
//! that strip of the screen reserved.

use std::collections::VecDeque;
use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use lumen_core::ipc::DOCK_WINDOW_CLASS;
use lumen_winapi::window_list;
use tracing::{error, info, warn};

/// Host-window timer id used to check on the dock.
pub const CHECK_TIMER: usize = 7;
/// How often to check, in milliseconds.
pub const CHECK_INTERVAL_MS: u32 = 2_000;

const MAX_CRASHES: usize = 5;
const CRASH_WINDOW: Duration = Duration::from_secs(60);
const POLITE_STOP_TIMEOUT: Duration = Duration::from_secs(3);

pub struct DockSupervisor {
    exe: PathBuf,
    child: Option<Child>,
    crashes: VecDeque<Instant>,
    gave_up: bool,
}

impl DockSupervisor {
    /// The dock binary sits next to the shell's own executable.
    pub fn new() -> Result<Self> {
        let exe = std::env::current_exe()
            .context("locating lumen-shell.exe")?
            .with_file_name("lumen-dock.exe");
        Ok(Self {
            exe,
            child: None,
            crashes: VecDeque::new(),
            gave_up: false,
        })
    }

    pub fn start(&mut self) {
        // A dock left behind by an earlier shell that crashed would hold the screen edge and
        // be unmanaged. Close it first, so there is only ever one.
        if window_list::request_close(DOCK_WINDOW_CLASS) {
            warn!("found a dock from an earlier run; asked it to close");
            std::thread::sleep(Duration::from_millis(800));
        }
        if !self.exe.exists() {
            error!(path = %self.exe.display(), "lumen-dock.exe not found next to lumen-shell.exe");
            self.gave_up = true;
            return;
        }
        match Command::new(&self.exe).spawn() {
            Ok(child) => {
                info!(pid = child.id(), "dock started");
                self.child = Some(child);
            }
            Err(err) => error!(error = %err, "could not start the dock"),
        }
    }

    /// Called from the host timer. Restarts the dock if it exited.
    pub fn check(&mut self) {
        if self.gave_up {
            return;
        }
        let exited = match self.child.as_mut().map(Child::try_wait) {
            Some(Ok(Some(status))) => Some(status),
            Some(Ok(None)) | None => None,
            Some(Err(err)) => {
                warn!(error = %err, "could not query the dock process");
                None
            }
        };
        let Some(status) = exited else { return };
        self.child = None;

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
                crashes = self.crashes.len(),
                "the dock keeps exiting; not restarting it again (see dock.log)"
            );
            self.gave_up = true;
            return;
        }
        warn!(%status, "the dock exited unexpectedly; restarting it");
        self.start();
    }

    /// Ask the dock to close and wait for it, so it releases its screen-edge reservation.
    /// Kills it only if it does not answer. Safe to call twice.
    pub fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        window_list::request_close(DOCK_WINDOW_CLASS);
        let deadline = Instant::now() + POLITE_STOP_TIMEOUT;
        while Instant::now() < deadline {
            if let Ok(Some(_)) = child.try_wait() {
                info!("dock stopped");
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        warn!("the dock did not close in time; killing it (its screen-edge reservation may linger until Explorer restarts)");
        let _ = child.kill();
        let _ = child.wait();
    }
}
