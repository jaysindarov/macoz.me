//! Run the programs Explorer would start at sign-in, for Full Shell Mode (`lumen-core::startup` has the rules).
//!
//! Sources: `Run` (current user and machine), `RunOnce` (current user, the value is removed first), and the user and
//! common `Startup` folders. Items the user turned off (`StartupApproved`) are skipped. This runs once per
//! sign-in: a flag in `HKCU\Volatile Environment`, which Windows clears at sign-out, remembers it, so a restarted
//! shell does not start everything twice.

use lumen_core::startup::{approved, is_startup_file};
use std::os::windows::process::CommandExt;
use tracing::{info, warn};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ, KEY_SET_VALUE};
use winreg::RegKey;

const RUN: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_ONCE: &str = r"Software\Microsoft\Windows\CurrentVersion\RunOnce";
const APPROVED_RUN: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run";
const APPROVED_FOLDER: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\StartupFolder";
const FLAG_KEY: &str = "Volatile Environment";
const FLAG: &str = "LumenStartupDone";

/// Start every enabled start-up item, once per sign-in. Returns how many were started.
pub fn run_once_per_sign_in() -> usize {
    let hkcu = RegKey::predef(HKEY_CURRENT_USER);
    if let Ok(key) = hkcu.open_subkey_with_flags(FLAG_KEY, KEY_READ) {
        if key.get_value::<String, _>(FLAG).is_ok() {
            info!("start-up programs already started in this sign-in");
            return 0;
        }
    }
    if let Ok((key, _)) = hkcu.create_subkey_with_flags(FLAG_KEY, KEY_SET_VALUE) {
        let _ = key.set_value(FLAG, &"1");
    }
    let mut started = 0;
    started += run_key(&hkcu, RUN, Some(&hkcu), false);
    started += run_key(&RegKey::predef(HKEY_LOCAL_MACHINE), RUN, Some(&hkcu), false);
    started += run_key(&hkcu, RUN_ONCE, None, true);
    started += run_folders(&hkcu);
    info!(started, "start-up programs started");
    started
}

fn approved_value(hkcu: &RegKey, key: &str, name: &str) -> bool {
    let bytes = hkcu
        .open_subkey_with_flags(key, KEY_READ)
        .ok()
        .and_then(|k| k.get_raw_value(name).ok())
        .map(|v| v.bytes);
    approved(bytes.as_deref())
}

fn run_key(root: &RegKey, subkey: &str, approvals: Option<&RegKey>, remove: bool) -> usize {
    let Ok(key) = root.open_subkey_with_flags(subkey, KEY_READ | KEY_SET_VALUE) else {
        return 0;
    };
    let items: Vec<(String, String)> = key
        .enum_values()
        .flatten()
        .filter_map(|(name, _)| key.get_value::<String, _>(&name).ok().map(|v| (name, v)))
        .collect();
    let mut n = 0;
    for (name, command) in items {
        if let Some(hkcu) = approvals {
            if !approved_value(hkcu, APPROVED_RUN, &name) {
                continue;
            }
        }
        if remove {
            let _ = key.delete_value(&name);
        }
        let command = command.trim_start_matches(['!', '*']).to_string();
        if start_command(&command) {
            n += 1;
        } else {
            warn!(%name, "could not start a start-up program");
        }
    }
    n
}

fn start_command(command: &str) -> bool {
    if command.trim().is_empty() {
        return false;
    }
    // `start` hands the command line to Windows exactly as Explorer would, without waiting for the program.
    std::process::Command::new("cmd.exe")
        .creation_flags(0x0800_0000) // CREATE_NO_WINDOW
        .raw_arg(format!("/D /C start \"\" {command}"))
        .spawn()
        .is_ok()
}

fn run_folders(hkcu: &RegKey) -> usize {
    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{
        FOLDERID_CommonStartup, FOLDERID_Startup, SHGetKnownFolderPath, KF_FLAG_DEFAULT,
    };
    let mut n = 0;
    for id in [&FOLDERID_Startup, &FOLDERID_CommonStartup] {
        // SAFETY: the shell allocates the path; it is freed with `CoTaskMemFree`.
        let dir = unsafe {
            match SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None) {
                Ok(p) => {
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const core::ffi::c_void));
                    s
                }
                Err(_) => None,
            }
        };
        let Some(dir) = dir else { continue };
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let name = entry.file_name().to_string_lossy().into_owned();
            if !is_startup_file(&name) || !approved_value(hkcu, APPROVED_FOLDER, &name) {
                continue;
            }
            let path = entry.path().to_string_lossy().into_owned();
            if start_command(&format!("\"{path}\"")) {
                n += 1;
            }
        }
    }
    n
}
