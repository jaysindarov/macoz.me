//! Uninstalling an app from Launchpad — `plan.md` Phase 4. Two kinds of app, two mechanisms:
//! Store/MSIX packages are removed through the package manager, classic programs through the
//! `UninstallString` they registered under "Apps & features". Nothing here asks the user; the
//! Launchpad confirms first.

use anyhow::{anyhow, bail, Context, Result};
use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

/// How an app can be removed.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Plan {
    /// A Store or MSIX package, by family name.
    Package { family: String },
    /// A classic program: the command line it registered.
    Command { line: String },
    /// No way found (a system component, or a program that does not register an uninstaller).
    None,
}

const ARP: [(bool, &str); 3] = [
    (true, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (
        true,
        r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
    (
        false,
        r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall",
    ),
];

/// Decide how to remove the app with this AppUserModelID and display name.
pub fn plan_for(aumid: &str, name: &str) -> Plan {
    // Packaged apps: `PackageFamilyName!AppId`, and the family name ends in a 13-character
    // publisher hash after an underscore.
    if let Some((family, _)) = aumid.split_once('!') {
        if family.rsplit_once('_').is_some_and(|(_, h)| h.len() == 13) {
            return Plan::Package {
                family: family.to_string(),
            };
        }
    }
    match uninstall_string(name) {
        Some(line) => Plan::Command { line },
        None => Plan::None,
    }
}

/// The registered uninstall command whose display name is `name` (exact first, then a unique
/// prefix match so "Git" does not pick "GitHub Desktop").
fn uninstall_string(name: &str) -> Option<String> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    let mut prefix_hit: Option<String> = None;
    for (machine, path) in ARP {
        let root = RegKey::predef(if machine {
            HKEY_LOCAL_MACHINE
        } else {
            HKEY_CURRENT_USER
        });
        let Ok(key) = root.open_subkey_with_flags(path, KEY_READ) else {
            continue;
        };
        for sub in key.enum_keys().flatten() {
            let Ok(app) = key.open_subkey_with_flags(&sub, KEY_READ) else {
                continue;
            };
            let Ok(display): Result<String, _> = app.get_value("DisplayName") else {
                continue;
            };
            // Updates and system components list themselves too, without an uninstaller.
            if app.get_value::<u32, _>("SystemComponent").unwrap_or(0) == 1 {
                continue;
            }
            let Ok(cmd): Result<String, _> = app.get_value("UninstallString") else {
                continue;
            };
            let display = display.to_lowercase();
            if display == want {
                return Some(cmd);
            }
            if prefix_hit.is_none() && (display.starts_with(&want) || want.starts_with(&display)) {
                prefix_hit = Some(cmd);
            }
        }
    }
    prefix_hit
}

/// Carry the plan out. Package removal blocks until Windows finishes, so call this from a
/// worker thread. Classic programs are started and left to show their own uninstaller.
pub fn run(plan: &Plan) -> Result<()> {
    match plan {
        Plan::None => bail!("Windows has no uninstaller on record for this app"),
        Plan::Command { line } => {
            use std::os::windows::process::CommandExt;
            const CREATE_NO_WINDOW: u32 = 0x0800_0000;
            let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
            let cmd = std::path::Path::new(&windir)
                .join("System32")
                .join("cmd.exe");
            std::process::Command::new(cmd)
                .raw_arg(format!("/c \"{line}\""))
                .creation_flags(CREATE_NO_WINDOW)
                .spawn()
                .context("starting the uninstaller")?;
            Ok(())
        }
        Plan::Package { family } => {
            let family = family.clone();
            std::thread::Builder::new()
                .name("macoz-uninstall".into())
                .spawn(move || remove_package(&family))
                .context("starting the uninstall thread")?
                .join()
                .map_err(|_| anyhow!("the uninstall thread panicked"))?
        }
    }
}

fn remove_package(family: &str) -> Result<()> {
    use windows::core::HSTRING;
    use windows::Management::Deployment::PackageManager;
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    // SAFETY: balanced below on this thread.
    let init = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
    let result = (|| -> Result<()> {
        let manager = PackageManager::new()?;
        let packages = manager
            .FindPackagesByUserSecurityIdPackageFamilyName(&HSTRING::new(), &HSTRING::from(family))
            .context("looking the package up")?;
        let mut removed = false;
        for package in packages {
            let full = package.Id()?.FullName()?;
            let outcome = manager
                .RemovePackageAsync(&full)?
                .get()
                .context("removing the package")?;
            let code = outcome.ExtendedErrorCode()?;
            if code.is_err() {
                bail!("{}", outcome.ErrorText()?);
            }
            removed = true;
        }
        if removed {
            Ok(())
        } else {
            bail!("the package is not installed for this user")
        }
    })();
    if init.is_ok() {
        // SAFETY: matches the successful init above.
        unsafe { CoUninitialize() };
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn packaged_ids_are_recognised() {
        assert_eq!(
            plan_for(
                "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App",
                "Calculator"
            ),
            Plan::Package {
                family: "Microsoft.WindowsCalculator_8wekyb3d8bbwe".into()
            }
        );
        // A classic path-style ID is not a package.
        assert!(!matches!(
            plan_for("{6D809377-6AF0-444B-8957-A3773F02200E}\\Foo\\foo.exe", ""),
            Plan::Package { .. }
        ));
    }
}
