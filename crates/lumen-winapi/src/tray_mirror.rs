//! Reading and clicking other apps' notification-area icons (`knowledge.md` #34).
//!
//! Version-fragile by nature: this follows Explorer's internals. Everything here can fail, and
//! failing must mean "no icons" or "the click did nothing", never a hang or a crash:
//! - the list comes from the registry and the process table (no Explorer involved);
//! - clicks go through UI Automation on a worker thread that is abandoned after a time limit;
//! - every UI Automation answer is checked, and unknown shapes are skipped.

use std::time::Duration;

use lumen_core::tray_items::{ui_name_matches, TrayIcon, TrayRecord};
use tracing::{debug, warn};

use crate::registry::{read_binary, read_string, subkey_names, Root};

const NOTIFY_ICON_SETTINGS: &str = r"Control Panel\NotifyIconSettings";

/// Every key under `NotifyIconSettings`. Windows 11 22H2 and later; empty before that or when
/// the key is missing, which turns mirroring off cleanly.
pub fn read_records() -> Vec<TrayRecord> {
    subkey_names(Root::CurrentUser, NOTIFY_ICON_SETTINGS)
        .into_iter()
        .map(|key| {
            let path = format!(r"{NOTIFY_ICON_SETTINGS}\{key}");
            TrayRecord {
                executable: read_string(Root::CurrentUser, &path, "ExecutablePath")
                    .unwrap_or_default(),
                tooltip: read_string(Root::CurrentUser, &path, "InitialTooltip")
                    .unwrap_or_default(),
                icon_png: read_binary(Root::CurrentUser, &path, "IconSnapshot").unwrap_or_default(),
                key,
            }
        })
        .collect()
}

/// File names of the running programs, from one process snapshot. No process is opened: the
/// full path of each would cost a handle per process every refresh.
pub fn running_programs() -> Vec<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Process32FirstW, Process32NextW, PROCESSENTRY32W,
        TH32CS_SNAPPROCESS,
    };
    let mut out = Vec::new();
    // SAFETY: the snapshot handle is closed before returning; `entry` has its size set as the
    // API requires; the file name is NUL-terminated within its fixed array.
    unsafe {
        let snap = CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0);
        if snap as isize == -1 {
            return out;
        }
        let mut entry: PROCESSENTRY32W = std::mem::zeroed();
        entry.dwSize = std::mem::size_of::<PROCESSENTRY32W>() as u32;
        let mut more = Process32FirstW(snap, &mut entry) != 0;
        while more {
            let len = entry
                .szExeFile
                .iter()
                .position(|&c| c == 0)
                .unwrap_or(entry.szExeFile.len());
            out.push(String::from_utf16_lossy(&entry.szExeFile[..len]));
            more = Process32NextW(snap, &mut entry) != 0;
        }
        CloseHandle(snap);
    }
    out
}

/// `%WINDIR%`, for telling Windows' own icons from other apps'.
pub fn windows_dir() -> String {
    std::env::var("WINDIR").unwrap_or_else(|_| r"C:\Windows".into())
}

/// The icons to mirror right now.
pub fn current_icons(own_exe_names: &[&str]) -> Vec<TrayIcon> {
    lumen_core::tray_items::visible_icons(
        &read_records(),
        &running_programs(),
        &windows_dir(),
        own_exe_names,
    )
}

/// Which mouse button to proxy.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickButton {
    Left,
    Right,
}

/// What a proxied click managed to do, for the log.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ClickOutcome {
    /// The icon's own button was invoked (left) or its context menu requested (right).
    Done,
    /// The icon was not in Explorer's tray: the hidden-icons flyout was opened instead, so the
    /// user can pick it there.
    OpenedOverflow,
    NotFound,
    Failed,
}

/// Proxy a click to `icon` on a worker thread and return immediately. The worker is on its
/// own COM apartment and gives up after `TIME_LIMIT`; nothing here waits on Explorer from the
/// caller's thread.
pub fn proxy_click_detached(icon: TrayIcon, button: ClickButton) {
    let spawned = std::thread::Builder::new()
        .name("lumen-tray-click".into())
        .spawn(move || {
            let outcome = uia::click(&icon, button);
            debug!(name = %icon.name, ?button, ?outcome, "tray click proxied");
        });
    if let Err(err) = spawned {
        warn!(error = %err, "could not start the tray click thread");
    }
}

/// How long the worker may spend before it stops looking for the icon.
pub const TIME_LIMIT: Duration = Duration::from_secs(4);

mod uia {
    use std::time::Instant;

    use windows::core::Interface;
    use windows::Win32::System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_MULTITHREADED,
    };
    use windows::Win32::UI::Accessibility::{
        CUIAutomation, IUIAutomation, IUIAutomationElement, IUIAutomationInvokePattern,
        TreeScope_Children, TreeScope_Descendants, UIA_InvokePatternId,
    };

    use super::{ui_name_matches, ClickButton, ClickOutcome, TrayIcon, TIME_LIMIT};

    struct Found {
        element: IUIAutomationElement,
    }

    fn children_of(
        auto: &IUIAutomation,
        parent: &IUIAutomationElement,
        scope: windows::Win32::UI::Accessibility::TreeScope,
    ) -> Vec<IUIAutomationElement> {
        let Ok(cond) = (unsafe { auto.CreateTrueCondition() }) else {
            return Vec::new();
        };
        let Ok(array) = (unsafe { parent.FindAll(scope, &cond) }) else {
            return Vec::new();
        };
        let len = unsafe { array.Length() }.unwrap_or(0);
        (0..len)
            .filter_map(|i| unsafe { array.GetElement(i) }.ok())
            .collect()
    }

    fn name(e: &IUIAutomationElement) -> String {
        unsafe { e.CurrentName() }
            .map(|b| b.to_string())
            .unwrap_or_default()
    }
    fn class(e: &IUIAutomationElement) -> String {
        unsafe { e.CurrentClassName() }
            .map(|b| b.to_string())
            .unwrap_or_default()
    }
    fn automation_id(e: &IUIAutomationElement) -> String {
        unsafe { e.CurrentAutomationId() }
            .map(|b| b.to_string())
            .unwrap_or_default()
    }

    fn top_level(auto: &IUIAutomation, class_name: &str) -> Option<IUIAutomationElement> {
        let root = unsafe { auto.GetRootElement() }.ok()?;
        children_of(auto, &root, TreeScope_Children)
            .into_iter()
            .find(|e| class(e) == class_name)
    }

    /// A third-party tray button in `window` whose name matches `icon`.
    fn find_in(
        auto: &IUIAutomation,
        window: &IUIAutomationElement,
        icon: &TrayIcon,
    ) -> Option<Found> {
        children_of(auto, window, TreeScope_Descendants)
            .into_iter()
            .find(|e| automation_id(e) == "NotifyItemIcon" && ui_name_matches(icon, &name(e)))
            .map(|element| Found { element })
    }

    fn act(found: &Found, button: ClickButton) -> bool {
        match button {
            ClickButton::Left => {
                let Ok(pattern) = (unsafe { found.element.GetCurrentPattern(UIA_InvokePatternId) })
                else {
                    return false;
                };
                let Ok(invoke) = pattern.cast::<IUIAutomationInvokePattern>() else {
                    return false;
                };
                unsafe { invoke.Invoke() }.is_ok()
            }
            ClickButton::Right => context_menu(found),
        }
    }

    /// Ask the icon for its context menu: focus its button and press the Menu key, which a
    /// focused tray button answers with its context menu. Works wherever the button can take
    /// focus, including a taskbar that is auto-hidden.
    fn context_menu(found: &Found) -> bool {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
            SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_APPS,
        };
        // Keys go to the foreground window, so the taskbar must be it. Lumen has just received
        // the click that started this, which is what lets it take the foreground.
        let tray = crate::taskbar::tray_hwnd();
        if !tray.is_null() {
            // SAFETY: a stale window handle makes the call fail harmlessly.
            unsafe { windows_sys::Win32::UI::WindowsAndMessaging::SetForegroundWindow(tray) };
        }
        if unsafe { found.element.SetFocus() }.is_err() {
            return false;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        let key = |flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: VK_APPS,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let inputs = [key(0), key(KEYEVENTF_KEYUP)];
        // SAFETY: `inputs` is a valid array of two INPUT structs and the size is its element size.
        unsafe { SendInput(2, inputs.as_ptr(), std::mem::size_of::<INPUT>() as i32) == 2 }
    }

    pub fn click(icon: &TrayIcon, button: ClickButton) -> ClickOutcome {
        let started = Instant::now();
        // SAFETY: balanced by `CoUninitialize` below on this thread.
        let initialised = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
        let outcome = (|| {
            let auto: IUIAutomation =
                unsafe { CoCreateInstance(&CUIAutomation, None, CLSCTX_INPROC_SERVER) }.ok()?;
            let tray = top_level(&auto, "Shell_TrayWnd")?;
            if let Some(found) = find_in(&auto, &tray, icon) {
                return Some(if act(&found, button) {
                    ClickOutcome::Done
                } else {
                    ClickOutcome::Failed
                });
            }
            // Not on the taskbar: it may be in the hidden-icons flyout. Open that and look.
            let opener = children_of(&auto, &tray, TreeScope_Descendants)
                .into_iter()
                .find(|e| name(e) == "Show Hidden Icons")?;
            let pattern = unsafe { opener.GetCurrentPattern(UIA_InvokePatternId) }.ok()?;
            unsafe { pattern.cast::<IUIAutomationInvokePattern>().ok()?.Invoke() }.ok()?;
            while started.elapsed() < TIME_LIMIT {
                std::thread::sleep(std::time::Duration::from_millis(150));
                if let Some(flyout) = top_level(&auto, "TopLevelWindowForOverflowXamlIsland") {
                    if let Some(found) = find_in(&auto, &flyout, icon) {
                        return Some(if act(&found, button) {
                            ClickOutcome::Done
                        } else {
                            ClickOutcome::Failed
                        });
                    }
                    return Some(ClickOutcome::OpenedOverflow);
                }
            }
            Some(ClickOutcome::NotFound)
        })()
        .unwrap_or(ClickOutcome::NotFound);
        if initialised {
            // SAFETY: matches the successful `CoInitializeEx` above.
            unsafe { CoUninitialize() };
        }
        outcome
    }
}
