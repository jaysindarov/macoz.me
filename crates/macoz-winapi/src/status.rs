//! Readers for the menu bar's status items: network, Bluetooth, volume, keyboard layout and
//! Do Not Disturb. Each answers "what is it now?" and `None` when the PC cannot have it, so a
//! missing device leaves its item out instead of showing a broken one.
//!
//! All of them are cheap one-shot reads, called on a slow timer by `macoz-menubar`
//! (`knowledge.md` #32); event subscriptions can replace the timer later.

use macoz_core::menubar::{ConsentEntry, Network, Sensor, Status};

/// How the PC reaches the internet, or `Offline`. `None` only if Windows cannot say.
pub fn network() -> Option<Network> {
    use windows::Networking::Connectivity::NetworkInformation;
    let profile = NetworkInformation::GetInternetConnectionProfile().ok();
    let Some(profile) = profile else {
        return Some(Network::Offline);
    };
    if profile.IsWlanConnectionProfile().unwrap_or(false) {
        let bars = profile
            .GetSignalBars()
            .ok()
            .and_then(|b| b.Value().ok())
            .unwrap_or(0);
        Some(Network::Wifi { bars })
    } else {
        Some(Network::Wired)
    }
}

/// Whether a Bluetooth radio exists, and if so whether it is on. Runs the WinRT call on a
/// short-lived thread in the multithreaded apartment: its async result cannot be waited for
/// on the menu bar's single-threaded one without risking a deadlock.
pub fn bluetooth() -> Option<bool> {
    let (tx, rx) = std::sync::mpsc::channel();
    let spawned = std::thread::Builder::new()
        .name("macoz-radios".into())
        .spawn(move || {
            use windows::Devices::Radios::{Radio, RadioKind, RadioState};
            use windows::Win32::System::Com::{
                CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED,
            };
            // SAFETY: balanced by `CoUninitialize` below, on this same thread.
            let initialised = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let answer = (|| {
                let radios = Radio::GetRadiosAsync().ok()?.get().ok()?;
                radios
                    .into_iter()
                    .find(|r| r.Kind().ok() == Some(RadioKind::Bluetooth))
                    .map(|r| r.State().ok() == Some(RadioState::On))
            })();
            if initialised {
                // SAFETY: matches the successful `CoInitializeEx` above.
                unsafe { CoUninitialize() };
            }
            let _ = tx.send(answer);
        });
    spawned.ok()?;
    rx.recv_timeout(std::time::Duration::from_millis(1500))
        .ok()
        .flatten()
}

/// Level (0–100) and mute state of the default speakers, `None` without an audio output.
/// The caller must be in a COM apartment.
pub fn volume() -> Option<(u8, bool)> {
    use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    // SAFETY: plain COM calls on interfaces we create and release; errors become `None`.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let endpoint: IAudioEndpointVolume = device.Activate(CLSCTX_ALL, None).ok()?;
        let level = endpoint.GetMasterVolumeLevelScalar().ok()?;
        let muted = endpoint.GetMute().ok()?.as_bool();
        Some(((level.clamp(0.0, 1.0) * 100.0).round() as u8, muted))
    }
}

/// Two-letter code (`EN`, `RU`) of the keyboard layout in use in the window in front, when
/// more than one layout is installed. One layout means nothing to switch, so no item.
pub fn input_language() -> Option<String> {
    use windows_sys::Win32::Globalization::{GetLocaleInfoW, LOCALE_SISO639LANGNAME};
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        GetKeyboardLayout, GetKeyboardLayoutList,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        GetForegroundWindow, GetWindowThreadProcessId,
    };
    // SAFETY: `GetKeyboardLayoutList` is called once to count and once to fill a buffer of that
    // size; the locale buffer is as large as the API documents for this field.
    unsafe {
        if GetKeyboardLayoutList(0, std::ptr::null_mut()) < 2 {
            return None;
        }
        let hwnd = GetForegroundWindow();
        let thread = if hwnd.is_null() {
            0
        } else {
            GetWindowThreadProcessId(hwnd, std::ptr::null_mut())
        };
        let layout = GetKeyboardLayout(thread) as usize;
        let lang_id = (layout & 0xFFFF) as u32;
        let mut buf = [0u16; 16];
        let n = GetLocaleInfoW(
            lang_id,
            LOCALE_SISO639LANGNAME,
            buf.as_mut_ptr(),
            buf.len() as i32,
        );
        if n <= 1 {
            return None;
        }
        Some(String::from_utf16_lossy(&buf[..(n - 1) as usize]).to_uppercase())
    }
}

/// Whether Do Not Disturb is on: Windows 11 turns toast notifications off globally
/// (`Notifications\Settings\NOC_GLOBAL_SETTING_TOASTS_ENABLED` = 0).
pub fn do_not_disturb() -> bool {
    crate::registry::read_u32(
        crate::registry::Root::CurrentUser,
        r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings",
        "NOC_GLOBAL_SETTING_TOASTS_ENABLED",
    ) == Some(0)
}

/// Everything at once. The caller must be in a COM apartment.
pub fn read_all() -> Status {
    Status {
        battery: crate::clock_power::battery(),
        network: network(),
        bluetooth: bluetooth(),
        volume: volume(),
        input_language: input_language(),
        do_not_disturb: do_not_disturb(),
        privacy: macoz_core::menubar::sensors_in_use(&privacy_readings()),
        tray: Vec::new(),
    }
}

const CONSENT_STORE: &str =
    r"Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore";

/// Every app's `LastUsedTimeStart`/`Stop` under one sensor, packaged apps and the
/// `NonPackaged` classic ones together. Windows keeps these records itself; they are what its
/// own privacy indicator reads.
pub fn consent_entries(sensor: Sensor) -> Vec<ConsentEntry> {
    use crate::registry::{read_u64, subkey_names, Root};
    let base = format!(r"{CONSENT_STORE}\{}", sensor.consent_key());
    let mut entries = Vec::new();
    let mut collect = |parent: &str| {
        for name in subkey_names(Root::CurrentUser, parent) {
            if name == "NonPackaged" {
                continue;
            }
            let key = format!(r"{parent}\{name}");
            entries.push(ConsentEntry {
                key: name,
                last_start: read_u64(Root::CurrentUser, &key, "LastUsedTimeStart").unwrap_or(0),
                last_stop: read_u64(Root::CurrentUser, &key, "LastUsedTimeStop").unwrap_or(0),
            });
        }
    };
    collect(&base);
    collect(&format!(r"{base}\NonPackaged"));
    entries
}

/// All sensors' records at once.
pub fn privacy_readings() -> Vec<(Sensor, Vec<ConsentEntry>)> {
    Sensor::ALL
        .iter()
        .map(|&s| (s, consent_entries(s)))
        .collect()
}
