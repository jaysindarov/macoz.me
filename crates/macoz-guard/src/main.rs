//! `macoz-guard` — what Windows starts as the shell in Full Shell Mode (`plan.md` Phase 9).
//!
//! It runs `macoz-shell.exe --full-shell` and watches it (`macoz_core::guard` holds the rules). A
//! shell that keeps dying at once is given up on: the registration is undone and Explorer starts,
//! so a bad shell costs a few seconds, not a black screen. It never exits while the session lives
//! (a Windows session ends when its shell does), so after giving up it supervises Explorer.
//!
//! Other ways out, none needing expertise: Ctrl+Alt+Shift+L quits Macoz and starts Explorer;
//! `macoz-restore.exe` (also runnable from Task Manager > Run new task) undoes the registration
//! and starts Explorer; an empty file called `guard.disabled` in `%APPDATA%\Macoz` makes the
//! guard go straight to Explorer; in Safe Mode Windows ignores a custom shell and so does the guard.
//!
//!     macoz-guard --status | --enable [--yes] | --disable

#![forbid(unsafe_code)]
// Windows starts this at sign-in; a console window would sit on the desktop. Command-line use
// (`--status`, `--enable`) attaches to the calling console instead.
#![windows_subsystem = "windows"]

use std::path::PathBuf;
use std::process::{Child, Command};
use std::time::{Duration, Instant};

use anyhow::Result;
use macoz_core::guard::{self, Exit, Next, State};
use macoz_core::{logging, paths};
use macoz_winapi::{dialog, shellreg};
use tracing::{error, info, warn};

fn state_file() -> Option<PathBuf> {
    Some(paths::data_dir().ok()?.join("guard.json"))
}

fn load() -> State {
    state_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .and_then(|t| serde_json::from_str(&t).ok())
        .unwrap_or_default()
}

fn save(s: &State) {
    if let Some(p) = state_file() {
        let _ = std::fs::write(p, serde_json::to_string(s).unwrap_or_default());
    }
}

fn sibling(name: &str) -> Option<PathBuf> {
    paths::sibling_exe(name)
}

fn start_shell() -> Option<Child> {
    let exe = sibling("macoz-shell.exe")?;
    Command::new(exe).arg("--full-shell").spawn().ok()
}

/// For tests only: `--explorer <path>` (given on the command line, never by Windows) starts that
/// program instead of Explorer, so recovery can be exercised without opening real windows.
fn explorer_override() -> Option<PathBuf> {
    let args: Vec<String> = std::env::args().collect();
    args.iter()
        .position(|a| a == "--explorer")
        .and_then(|i| args.get(i + 1))
        .map(PathBuf::from)
}

fn start_explorer() -> Option<Child> {
    if let Some(p) = explorer_override() {
        return Command::new(p).spawn().ok();
    }
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    Command::new(PathBuf::from(windir).join("explorer.exe"))
        .spawn()
        .ok()
}

/// Run Explorer for the rest of the session, restarting it if it dies. Never returns: if this
/// process ended, Windows would end the session.
fn explorer_forever() -> ! {
    let mut quick = 0u32;
    loop {
        let started = Instant::now();
        match start_explorer() {
            Some(mut c) => {
                let _ = c.wait();
            }
            None => error!("could not start Explorer"),
        }
        // Explorer started by the guard hands over to the real shell process and may exit at once;
        // pause so a failing start cannot spin.
        if started.elapsed() < Duration::from_secs(3) {
            quick += 1;
            std::thread::sleep(Duration::from_secs(if quick > 5 { 10 } else { 2 }));
        } else {
            quick = 0;
        }
    }
}

fn give_up_on_macoz() {
    match shellreg::disable() {
        Ok(true) => info!("the Macoz shell registration was removed"),
        Ok(false) => info!("there was no Macoz shell registration to remove"),
        Err(err) => {
            warn!(error = %err, "could not remove the shell registration; macoz-restore.exe can")
        }
    }
    save(&State::default());
}

fn run_as_shell() -> ! {
    let mut state = load();
    let disabled_file = paths::data_dir().ok().map(|d| d.join("guard.disabled"));
    if disabled_file.as_ref().is_some_and(|p| p.exists()) {
        info!("guard.disabled is present; starting Explorer");
        explorer_forever();
    }
    if guard::skip_macoz_at_start(&state, shellreg::safe_mode()) {
        warn!(
            failures = state.failures,
            "skipping Macoz at start (too many failures, or Safe Mode)"
        );
        give_up_on_macoz();
        explorer_forever();
    }
    loop {
        let started = Instant::now();
        let Some(mut child) = start_shell() else {
            error!("macoz-shell.exe could not be started");
            state.failures += guard::MAX_FAILURES; // nothing to run: give up now
            save(&state);
            give_up_on_macoz();
            explorer_forever();
        };
        // Count this start as a failure *before* it ends, so a guard that is itself killed leaves
        // the evidence; a healthy run clears it below.
        let before = state;
        state.failures += 1;
        save(&state);
        state = before;
        // A shell that is still up after a minute is healthy: forget the evidence even if the
        // session ends (and with it this process) before the shell does.
        std::thread::spawn(|| {
            std::thread::sleep(Duration::from_millis(guard::HEALTHY_MS));
            save(&State::default());
        });
        let status = child.wait();
        let ran = started.elapsed().as_millis() as u64;
        let exit = match status {
            Ok(s) if s.code() == Some(0) => Exit::Quit,
            _ => Exit::Failed,
        };
        let next = guard::decide(&mut state, ran, exit);
        info!(
            ran_ms = ran,
            ?exit,
            ?next,
            failures = state.failures,
            "the shell ended"
        );
        save(&state);
        match next {
            Next::Restart { delay_ms } => std::thread::sleep(Duration::from_millis(delay_ms)),
            Next::GiveUp => {
                give_up_on_macoz();
                explorer_forever();
            }
            Next::ExplorerThisSession => explorer_forever(),
        }
    }
}

fn main() -> Result<()> {
    let _log = logging::init("guard").ok();
    macoz_winapi::console::attach_parent();
    let args: Vec<String> = std::env::args().skip(1).collect();
    let has = |f: &str| args.iter().any(|a| a == f);
    if has("--status") {
        println!(
            "registered shell: {}",
            shellreg::registered().unwrap_or_else(|| "(none: Windows uses Explorer)".into())
        );
        println!("a shell is running now: {}", shellreg::shell_present());
        println!("failure count: {}", load().failures);
        return Ok(());
    }
    if has("--disable") {
        let undone = shellreg::disable()?;
        println!(
            "{}",
            if undone {
                "Full Shell Mode is off. Explorer will be your shell at the next sign-in."
            } else {
                "Full Shell Mode was not on."
            }
        );
        return Ok(());
    }
    if has("--enable") {
        let me = std::env::current_exe()?;
        if sibling("macoz-shell.exe").is_none() || sibling("macoz-restore.exe").is_none() {
            anyhow::bail!("macoz-shell.exe and macoz-restore.exe must be next to macoz-guard.exe");
        }
        let warning = "Full Shell Mode replaces Windows Explorer as your desktop at the next sign-in.\n\nIf Macoz cannot start, a watchdog starts Explorer again after a few seconds. You can always:\n  - press Ctrl+Alt+Shift+L to quit Macoz and get Explorer,\n  - run macoz-restore.exe (Task Manager > Run new task),\n  - start Windows in Safe Mode, which ignores a custom shell.\n\nTurn it on?";
        if !has("--yes") && !dialog::confirm("Macoz Full Shell Mode", warning) {
            println!("not changed");
            return Ok(());
        }
        save(&State::default());
        shellreg::enable(&me)?;
        println!("Full Shell Mode is on from the next sign-in. Undo: macoz-guard --disable");
        return Ok(());
    }
    run_as_shell()
}
