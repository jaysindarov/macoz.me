//! Macoz's folder icon in File Explorer and on Windows' desktop, machine-wide and opt-in
//! (`knowledge.md` #51).
//!
//! Windows takes a generic folder icon only from `HKLM\...\Explorer\Shell Icons`, so this is the
//! one place Macoz writes a machine-wide key, and only after the person says yes to Windows'
//! administrator prompt. The elevated half ([`run_elevated_from_args`]) runs in a copy of the
//! calling program started with `--machine-folder-icons on|off`; it writes the icon to
//! `%ProgramData%\Macoz\icons` (readable by every account) and keeps the values it replaced
//! next to it, so any administrator, the uninstaller or `macoz-restore` can put them back.
//! Explorer reads these values when it starts, so the caller then restarts it through the
//! Restart Manager, the way installers do.

use std::path::PathBuf;

use anyhow::{bail, Context, Result};
use macoz_core::look::{self, FolderIconsRecord};
use tracing::{info, warn};
use winreg::enums::{HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

use crate::wide::to_wide;

/// The command-line switch of the elevated half.
pub const ARG: &str = "--machine-folder-icons";

/// `%ProgramData%\Macoz\icons`.
fn icons_dir() -> Result<PathBuf> {
    let base = std::env::var_os("ProgramData").context("ProgramData is not set")?;
    Ok(PathBuf::from(base).join("Macoz").join("icons"))
}

fn read_machine(value: &str) -> Option<String> {
    RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(look::SHELL_ICONS_KEY, KEY_READ)
        .ok()?
        .get_value::<String, _>(value)
        .ok()
}

/// Whether Windows currently uses Macoz's folder icon. Needs no administrator rights.
pub fn is_on() -> bool {
    let Ok(dir) = icons_dir() else {
        return false;
    };
    let ours = look::folder_icon_value(&dir.join(look::FOLDER_ICO).to_string_lossy());
    read_machine(look::FOLDER_SHELL_ICONS[0]).is_some_and(|v| v.eq_ignore_ascii_case(&ours))
}

/// How asking for the change went.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// Done; Explorer needs a restart to show it.
    Changed,
    /// Already as asked; nothing to do.
    AlreadySo,
    /// The person said No to the administrator prompt (or could not give an administrator's
    /// password).
    Declined,
}

/// Turn the machine-wide folder icon on or off, asking Windows for administrator rights. Blocks
/// until the elevated copy of this program has finished.
pub fn request(on: bool) -> Result<Outcome> {
    if is_on() == on {
        return Ok(Outcome::AlreadySo);
    }
    let exe = std::env::current_exe().context("finding this program")?;
    let params = format!("{ARG} {}", if on { "on" } else { "off" });
    match run_as_admin(&exe, &params)? {
        None => Ok(Outcome::Declined),
        Some(0) => Ok(Outcome::Changed),
        Some(code) => bail!("the administrator step failed (exit code {code}); see the logs"),
    }
}

/// Start `exe` elevated and wait. `None` when the person declined the prompt.
fn run_as_admin(exe: &std::path::Path, params: &str) -> Result<Option<u32>> {
    use windows_sys::Win32::Foundation::{CloseHandle, GetLastError, ERROR_CANCELLED};
    use windows_sys::Win32::System::Threading::{
        GetExitCodeProcess, WaitForSingleObject, INFINITE,
    };
    use windows_sys::Win32::UI::Shell::{
        ShellExecuteExW, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_HIDE;

    let verb = to_wide("runas");
    let file = to_wide(&exe.to_string_lossy());
    let params = to_wide(params);
    // SAFETY: a plain struct we fill; every string outlives the call; the process handle is
    // closed below.
    unsafe {
        let mut sei: SHELLEXECUTEINFOW = std::mem::zeroed();
        sei.cbSize = std::mem::size_of::<SHELLEXECUTEINFOW>() as u32;
        sei.fMask = SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC;
        sei.lpVerb = verb.as_ptr();
        sei.lpFile = file.as_ptr();
        sei.lpParameters = params.as_ptr();
        sei.nShow = SW_HIDE;
        if ShellExecuteExW(&mut sei) == 0 {
            let err = GetLastError();
            if err == ERROR_CANCELLED {
                return Ok(None);
            }
            bail!("could not ask for administrator rights (error {err})");
        }
        if sei.hProcess.is_null() {
            bail!("the administrator step did not start");
        }
        WaitForSingleObject(sei.hProcess, INFINITE);
        let mut code = 1u32;
        GetExitCodeProcess(sei.hProcess, &mut code);
        CloseHandle(sei.hProcess);
        Ok(Some(code))
    }
}

/// The elevated half. Call first thing in `main`: `Some(exit code)` when this run is the
/// elevated copy (the program should exit with it), `None` otherwise.
pub fn run_elevated_from_args() -> Option<i32> {
    let args: Vec<String> = std::env::args().collect();
    let i = args.iter().position(|a| a == ARG)?;
    let on = match args.get(i + 1).map(String::as_str) {
        Some("on") => true,
        Some("off") => false,
        _ => return Some(2),
    };
    let res = if on { turn_on() } else { turn_off() };
    Some(match res {
        Ok(()) => {
            info!(on, "machine-wide folder icon switched");
            0
        }
        Err(err) => {
            warn!(on, error = %format!("{err:#}"), "machine-wide folder icon switch failed");
            1
        }
    })
}

fn turn_on() -> Result<()> {
    let dir = icons_dir()?;
    std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
    let ico = dir.join(look::FOLDER_ICO);
    std::fs::write(&ico, look::folder_ico())
        .with_context(|| format!("writing {}", ico.display()))?;
    let value = look::folder_icon_value(&ico.to_string_lossy());

    // Keep what was there first, once: turning it on twice must not record our own value.
    let record_path = dir.join(look::FOLDER_RECORD);
    if !record_path.exists() {
        let record = FolderIconsRecord {
            previous: look::FOLDER_SHELL_ICONS
                .iter()
                .map(|v| (v.to_string(), read_machine(v)))
                .collect(),
        };
        std::fs::write(&record_path, serde_json::to_vec_pretty(&record)?)
            .with_context(|| format!("writing {}", record_path.display()))?;
    }
    let (key, _) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .create_subkey_with_flags(look::SHELL_ICONS_KEY, KEY_SET_VALUE)
        .context("opening Shell Icons for writing")?;
    for v in look::FOLDER_SHELL_ICONS {
        key.set_value(v, &value)
            .with_context(|| format!("writing Shell Icons\\{v}"))?;
    }
    Ok(())
}

fn turn_off() -> Result<()> {
    let dir = icons_dir()?;
    let record_path = dir.join(look::FOLDER_RECORD);
    let record: FolderIconsRecord = std::fs::read(&record_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    if let Ok(key) = RegKey::predef(HKEY_LOCAL_MACHINE)
        .open_subkey_with_flags(look::SHELL_ICONS_KEY, KEY_SET_VALUE | KEY_READ)
    {
        for v in look::FOLDER_SHELL_ICONS {
            let previous = record
                .previous
                .iter()
                .find(|(name, _)| name == v)
                .and_then(|(_, p)| p.clone());
            match previous {
                Some(p) => key.set_value(v, &p)?,
                None => match key.delete_value(v) {
                    Ok(()) => {}
                    Err(e) if e.kind() == std::io::ErrorKind::NotFound => {}
                    Err(e) => return Err(e).with_context(|| format!("deleting Shell Icons\\{v}")),
                },
            }
        }
        // Leave no empty key behind if Macoz made it.
        if key.enum_values().next().is_none() && key.enum_keys().next().is_none() {
            drop(key);
            let _ = RegKey::predef(HKEY_LOCAL_MACHINE).delete_subkey(look::SHELL_ICONS_KEY);
        }
    }
    let _ = std::fs::remove_file(&record_path);
    // The icon file is left out: Explorer may still hold it until it restarts. It is tiny.
    Ok(())
}

/// Restart File Explorer so it reads the new folder icon: the Restart Manager asks it to close
/// (it saves its state) and starts it again. Nothing happens in Full Shell Mode, where Explorer
/// is not the shell. Returns whether Explorer was restarted.
pub fn restart_explorer() -> Result<bool> {
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME};
    use windows_sys::Win32::System::RestartManager::{
        RmEndSession, RmRegisterResources, RmRestart, RmShutdown, RmStartSession,
        CCH_RM_SESSION_KEY, RM_UNIQUE_PROCESS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, GetWindowThreadProcessId};

    let class = to_wide("Shell_TrayWnd");
    // SAFETY: every buffer and out-parameter outlives its call; handles are closed; the
    // session is ended on every path after it starts.
    unsafe {
        let tray = FindWindowW(class.as_ptr(), std::ptr::null());
        if tray.is_null() {
            return Ok(false);
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(tray, &mut pid);
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return Ok(false);
        }
        let mut name = [0u16; 512];
        let mut len = name.len() as u32;
        let named = QueryFullProcessImageNameW(process, 0, name.as_mut_ptr(), &mut len) != 0;
        let is_explorer = named
            && String::from_utf16_lossy(&name[..len as usize])
                .to_ascii_lowercase()
                .ends_with("\\explorer.exe");
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut a, mut b, mut c) = (zero, zero, zero, zero);
        let timed = GetProcessTimes(process, &mut created, &mut a, &mut b, &mut c) != 0;
        CloseHandle(process);
        if !is_explorer || !timed {
            // Full Shell Mode: Macoz's own shell owns the taskbar window.
            return Ok(false);
        }

        let mut session = 0u32;
        let mut key = [0u16; CCH_RM_SESSION_KEY as usize + 1];
        let err = RmStartSession(&mut session, 0, key.as_mut_ptr());
        if err != 0 {
            bail!("Restart Manager did not start (error {err})");
        }
        let target = RM_UNIQUE_PROCESS {
            dwProcessId: pid,
            ProcessStartTime: created,
        };
        let mut result = RmRegisterResources(
            session,
            0,
            std::ptr::null(),
            1,
            &target,
            0,
            std::ptr::null(),
        );
        if result == 0 {
            result = RmShutdown(session, 0, None);
        }
        if result == 0 {
            result = RmRestart(session, 0, None);
        }
        RmEndSession(session);
        if result != 0 {
            bail!("File Explorer did not restart (error {result})");
        }
    }
    // Explorer normally comes back by itself; start it if it has not within a few seconds.
    let until = std::time::Instant::now() + std::time::Duration::from_secs(6);
    while std::time::Instant::now() < until {
        // SAFETY: `class` is NUL-terminated and outlives the call.
        if !unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) }.is_null() {
            info!("File Explorer restarted for the folder icon");
            return Ok(true);
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    std::process::Command::new(PathBuf::from(windir).join("explorer.exe"))
        .spawn()
        .context("starting File Explorer again")?;
    info!("File Explorer started again for the folder icon");
    Ok(true)
}
