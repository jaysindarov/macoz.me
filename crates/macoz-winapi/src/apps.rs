//! The installed-app inventory — `plan.md` Phase 1, `knowledge.md` §6.
//!
//! Everything comes from the shell namespace folder `shell:AppsFolder`, which is the one
//! place that lists **both** classic Win32 programs and MSIX/UWP apps with the same
//! interface. Enumerating Start-menu shortcuts instead misses every Store app; reading
//! the registry's uninstall list finds things that are not launchable.
//!
//! An app's identity here is its AppUserModelID. That is also how it is launched
//! (`shell:AppsFolder\<aumid>`), so the dock never needs to know whether a pinned item
//! is a `.exe` or a package.

use anyhow::{Context, Result};
use windows::core::{HSTRING, PCWSTR};
use windows::Win32::System::Com::{
    CoInitializeEx, CoTaskMemFree, CoUninitialize, COINIT_APARTMENTTHREADED,
};
use windows::Win32::UI::Shell::{
    BHID_EnumItems, IEnumShellItems, IShellItem, SHCreateItemFromParsingName, ShellExecuteW,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};
use windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Shell namespace path of the folder that lists every launchable app.
const APPS_FOLDER: &str = "shell:AppsFolder";

/// One installed, launchable application.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AppEntry {
    /// AppUserModelID — stable across updates, and what we launch and pin by.
    pub aumid: String,
    /// What the user calls it.
    pub display_name: String,
    /// The executable it runs, when Windows can tell: a shortcut's target, or a known-folder
    /// app ID resolved to a real path. `None` for packaged apps, which are matched to their
    /// windows by AppUserModelID instead.
    pub target_path: Option<String>,
}

/// COM apartment guard. COM is per-thread, so whichever thread enumerates apps must hold
/// one of these for as long as it touches shell interfaces.
pub struct ComApartment;

impl ComApartment {
    pub fn enter() -> Result<Self> {
        // SAFETY: balanced by `CoUninitialize` in `Drop` on this same thread.
        let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
        if hr.is_err() {
            anyhow::bail!("CoInitializeEx failed: {hr:?}");
        }
        Ok(Self)
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        // SAFETY: matches the `CoInitializeEx` in `enter`, same thread.
        unsafe { CoUninitialize() };
    }
}

/// Every launchable app on the machine, sorted by display name.
///
/// The caller must already be in a COM apartment (`ComApartment::enter`).
pub fn list() -> Result<Vec<AppEntry>> {
    let folder: IShellItem = unsafe {
        SHCreateItemFromParsingName(&HSTRING::from(APPS_FOLDER), None)
            .context("opening shell:AppsFolder")?
    };

    let items: IEnumShellItems = unsafe {
        folder
            .BindToHandler(None, &BHID_EnumItems)
            .context("binding the app folder enumerator")?
    };

    let mut apps = Vec::new();
    loop {
        let mut batch: [Option<IShellItem>; 1] = [None];
        let mut fetched = 0u32;
        // SAFETY: `batch` is sized to match; `fetched` says how much was written.
        let hr = unsafe { items.Next(&mut batch, Some(&mut fetched)) };
        if hr.is_err() || fetched == 0 {
            break;
        }
        let Some(item) = batch[0].take() else { break };

        if let Some(entry) = describe(&item) {
            apps.push(entry);
        }
    }

    apps.sort();
    apps.dedup();
    Ok(apps)
}

fn describe(item: &IShellItem) -> Option<AppEntry> {
    let display_name = display_name_raw(item, SIGDN_NORMALDISPLAY)?;

    // The app ID is the item's name relative to the AppsFolder. It may itself contain
    // backslashes (`{FOLDERID}\relative\path.exe`), so it must never be cut at the last one:
    // that bug turned `{1AC14E77-...}\LiveCaptions.exe` into `LiveCaptions.exe` on the first
    // real Windows run. Ask Windows for the relative name; fall back to parsing the absolute one.
    let aumid = display_name_raw(item, SIGDN_PARENTRELATIVEPARSING)
        .filter(|id| !id.is_empty())
        .or_else(|| {
            display_name_raw(item, SIGDN_DESKTOPABSOLUTEPARSING)
                .and_then(|abs| macoz_core::app_id::from_absolute_parsing_name(&abs))
        })?;

    if display_name.is_empty() {
        return None;
    }
    let target_path = shortcut_target(item).or_else(|| known_folder_target(&aumid));
    Some(AppEntry {
        aumid,
        display_name,
        target_path,
    })
}

/// Where a Start-menu shortcut points (`System.Link.TargetParsingPath`).
fn shortcut_target(item: &IShellItem) -> Option<String> {
    use windows::core::Interface;
    use windows::Win32::Storage::EnhancedStorage::PKEY_Link_TargetParsingPath;
    use windows::Win32::UI::Shell::IShellItem2;

    let item2: IShellItem2 = item.cast().ok()?;
    // SAFETY: the shell allocates the string; it is freed with CoTaskMemFree.
    unsafe {
        let text = item2.GetString(&PKEY_Link_TargetParsingPath).ok()?;
        let result = text.to_string().ok();
        CoTaskMemFree(Some(text.0 as *const core::ffi::c_void));
        result.filter(|s| !s.is_empty())
    }
}

/// A program the user dropped on the dock: the `.exe` it points to.
///
/// A `.lnk` is resolved to its destination, an `.exe` is itself; anything else (documents,
/// folders, shortcuts to either) is not an app and gives `None`. The caller must be in a COM
/// apartment.
pub fn program_from_dropped_file(path: &str) -> Option<String> {
    let lower = path.to_ascii_lowercase();
    let target = if lower.ends_with(".lnk") {
        let item: IShellItem =
            unsafe { SHCreateItemFromParsingName(&HSTRING::from(path), None).ok()? };
        shortcut_target(&item)?
    } else {
        path.to_string()
    };
    (target.to_ascii_lowercase().ends_with(".exe") && std::path::Path::new(&target).is_file())
        .then_some(target)
}

/// Resolve a path-shaped app ID (`{FOLDERID}\\relative\\path.exe`) to a real path.
fn known_folder_target(app_id: &str) -> Option<String> {
    use windows::core::GUID;
    use windows::Win32::UI::Shell::{SHGetKnownFolderPath, KF_FLAG_DEFAULT};

    let (guid, relative) = macoz_core::app_id::split_known_folder(app_id)?;
    let folder = GUID::try_from(guid).ok()?;
    // SAFETY: the shell allocates the path; it is freed with CoTaskMemFree.
    unsafe {
        let base = SHGetKnownFolderPath(&folder, KF_FLAG_DEFAULT, None).ok()?;
        let result = base.to_string().ok();
        CoTaskMemFree(Some(base.0 as *const core::ffi::c_void));
        Some(format!("{}\\{}", result?, relative))
    }
}

pub(crate) fn display_name_raw(
    item: &IShellItem,
    kind: windows::Win32::UI::Shell::SIGDN,
) -> Option<String> {
    // SAFETY: the shell allocates the string; we free it with `CoTaskMemFree`, as the
    // contract requires, on every path.
    unsafe {
        let pwstr = item.GetDisplayName(kind).ok()?;
        let text = pwstr.to_string().ok();
        CoTaskMemFree(Some(pwstr.0 as *const core::ffi::c_void));
        text
    }
}

/// Launch an app without waiting for it. `ShellExecuteW` on an AppsFolder item returns only
/// once the app has started, which took 5–10 s for File Explorer and Settings in the test VM;
/// on the dock's thread that froze magnification, clicks and window tracking meanwhile. The
/// launch runs on a short-lived thread with its own COM apartment instead; failures are
/// logged there.
pub fn launch_detached(aumid: &str) {
    // File Explorer opens as Macoz's Finder window, at the home folder.
    if aumid.eq_ignore_ascii_case("Microsoft.Windows.Explorer") {
        let home = std::env::var("USERPROFILE").unwrap_or_else(|_| "C:\\".into());
        if open_in_finder(&home) {
            return;
        }
    }
    shell_open_detached(format!("{APPS_FOLDER}\\{aumid}"));
}

/// Whether folders open in Macoz's Finder window (`general.finder`, read once per process).
pub fn finder_enabled() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        macoz_core::Config::read_existing()
            .map(|c| c.general.finder)
            .unwrap_or(true)
    })
}

/// Open `folder` in Macoz's Finder window. False when it is off or missing (then the caller
/// falls back to File Explorer).
pub fn open_in_finder(folder: &str) -> bool {
    finder_enabled() && macoz_core::paths::spawn_sibling("macoz-finder.exe", &[folder])
}

/// Open any shell target (`shell:` folder, file, AppsFolder item) on a short-lived thread.
pub fn shell_open_detached(target: String) {
    let folder = target.eq_ignore_ascii_case("shell:RecycleBinFolder")
        || target.eq_ignore_ascii_case("shell:MyComputerFolder")
        || (!target.starts_with("shell:") && std::path::Path::new(&target).is_dir());
    if folder && open_in_finder(&target) {
        return;
    }
    let spawned = std::thread::Builder::new()
        .name("macoz-launch".into())
        .spawn(move || {
            let _com = match ComApartment::enter() {
                Ok(com) => com,
                Err(err) => {
                    tracing::warn!(%target, error = %err, "open failed");
                    return;
                }
            };
            if let Err(err) = shell_open(&target) {
                tracing::warn!(%target, error = %err, "open failed");
            }
        });
    if let Err(err) = spawned {
        tracing::warn!(error = %err, "could not start a launch thread");
    }
}

/// Launch an app by its AppUserModelID and wait until Windows has started it. Works for
/// Win32 and packaged apps alike. The caller must be in a COM apartment.
pub fn launch(aumid: &str) -> Result<()> {
    shell_open(&format!("{APPS_FOLDER}\\{aumid}"))
}

/// `ShellExecuteW` a shell target and wait for it. The caller must be in a COM apartment.
fn shell_open(target: &str) -> Result<()> {
    let wide = HSTRING::from(target);
    // SAFETY: both strings outlive the call; a failure is reported via the return value.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    // ShellExecuteW returns a fake HINSTANCE; <= 32 means failure.
    if result.0 as isize > 32 {
        return Ok(());
    }
    // Without Explorer (Full Shell Mode) the `shell:AppsFolder` namespace cannot open an item. A packaged app
    // can still be started through the activation manager, and a classic program from its real path.
    if let Some(aumid) = target.strip_prefix(&format!("{APPS_FOLDER}\\")) {
        let activation = match activate_packaged(aumid) {
            Ok(()) => return Ok(()),
            Err(err) => format!("{err:#}"),
        };
        if let Some(path) = known_folder_target(aumid) {
            if open_path(&path) {
                return Ok(());
            }
        }
        anyhow::bail!(
            "ShellExecuteW refused to open {target}; the activation manager said: {activation}"
        );
    }
    anyhow::bail!("ShellExecuteW refused to open {target}");
}

/// Start a packaged app by AppUserModelID with `IApplicationActivationManager`; needs no Explorer.
fn activate_packaged(aumid: &str) -> Result<()> {
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_LOCAL_SERVER};
    use windows::Win32::UI::Shell::{
        ApplicationActivationManager, IApplicationActivationManager, AO_NONE,
    };
    // SAFETY: the caller holds a COM apartment; the strings outlive the call.
    unsafe {
        let manager: IApplicationActivationManager =
            CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_LOCAL_SERVER)
                .context("creating the activation manager")?;
        manager
            .ActivateApplication(&HSTRING::from(aumid), PCWSTR::null(), AO_NONE)
            .map_err(|e| anyhow::anyhow!("activating the app: {e}"))?;
    }
    Ok(())
}

/// `ShellExecuteW` a plain file path; true when Windows accepted it.
fn open_path(path: &str) -> bool {
    let wide = HSTRING::from(path);
    // SAFETY: the string outlives the call.
    let result = unsafe {
        ShellExecuteW(
            None,
            PCWSTR::null(),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    result.0 as isize > 32
}
