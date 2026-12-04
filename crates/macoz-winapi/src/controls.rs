//! Backends for the Control Center: what Windows says now, and the calls that change it.
//!
//! Every reader returns `None` when the PC cannot do the thing, so the panel leaves the control
//! out. Everything that may block (radios, media sessions) runs on a short-lived thread in the
//! multithreaded apartment with a time limit, as in `status::bluetooth`.

use std::sync::mpsc;
use std::time::Duration;

use macoz_core::panels::NowPlaying;

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const NOTIFICATION_SETTINGS: &str =
    r"Software\Microsoft\Windows\CurrentVersion\Notifications\Settings";

/// Run `job` on a short-lived MTA thread and wait up to `limit` for its answer.
fn on_mta_thread<T: Send + 'static>(
    limit: Duration,
    job: impl FnOnce() -> Option<T> + Send + 'static,
) -> Option<T> {
    use windows::Win32::System::Com::{CoInitializeEx, CoUninitialize, COINIT_MULTITHREADED};
    let (tx, rx) = mpsc::channel();
    std::thread::Builder::new()
        .name("macoz-winrt".into())
        .spawn(move || {
            // SAFETY: balanced by `CoUninitialize` below, on this same thread.
            let ok = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED).is_ok() };
            let answer = job();
            if ok {
                // SAFETY: matches the successful `CoInitializeEx` above.
                unsafe { CoUninitialize() };
            }
            let _ = tx.send(answer);
        })
        .ok()?;
    rx.recv_timeout(limit).ok().flatten()
}

// --- Appearance and Focus ---------------------------------------------------------------

/// True when apps use the dark theme.
pub fn dark_mode() -> bool {
    crate::registry::read_u32(
        crate::registry::Root::CurrentUser,
        PERSONALIZE,
        "AppsUseLightTheme",
    ) == Some(0)
}

/// Switch apps and the system between dark and light, and tell running programs.
pub fn set_dark_mode(dark: bool) -> anyhow::Result<()> {
    let light = u32::from(!dark);
    crate::registry::write_u32_current_user(PERSONALIZE, "AppsUseLightTheme", light)?;
    crate::registry::write_u32_current_user(PERSONALIZE, "SystemUsesLightTheme", light)?;
    broadcast_setting_change("ImmersiveColorSet");
    Ok(())
}

fn broadcast_setting_change(area: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, HWND_BROADCAST, SMTO_ABORTIFHUNG, WM_SETTINGCHANGE,
    };
    let wide = crate::wide::to_wide(area);
    // SAFETY: `wide` is NUL-terminated and outlives the call; the timeout stops a hung window
    // from blocking us.
    unsafe {
        let mut result = 0usize;
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            wide.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            300,
            &mut result,
        );
    }
}

/// Focus / Do Not Disturb: toasts are switched off globally.
pub fn focus_on() -> bool {
    crate::status::do_not_disturb()
}

pub fn set_focus(on: bool) -> anyhow::Result<()> {
    crate::registry::write_u32_current_user(
        NOTIFICATION_SETTINGS,
        "NOC_GLOBAL_SETTING_TOASTS_ENABLED",
        u32::from(!on),
    )
}

// --- Radios -------------------------------------------------------------------------------

/// Which radio to read or change.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RadioWanted {
    Wifi,
    Bluetooth,
}

/// Whether the PC has this radio and whether it is on. `None` without the hardware.
pub fn radio_state(wanted: RadioWanted) -> Option<bool> {
    use windows::Devices::Radios::{Radio, RadioKind, RadioState};
    on_mta_thread(Duration::from_millis(1500), move || {
        let kind = match wanted {
            RadioWanted::Wifi => RadioKind::WiFi,
            RadioWanted::Bluetooth => RadioKind::Bluetooth,
        };
        let radios = Radio::GetRadiosAsync().ok()?.get().ok()?;
        radios
            .into_iter()
            .find(|r| r.Kind().ok() == Some(kind))
            .map(|r| r.State().ok() == Some(RadioState::On))
    })
}

/// Turn a radio on or off. False if there is no such radio or Windows refused.
pub fn set_radio(wanted: RadioWanted, on: bool) -> bool {
    use windows::Devices::Radios::{Radio, RadioAccessStatus, RadioKind, RadioState};
    on_mta_thread(Duration::from_secs(4), move || {
        let kind = match wanted {
            RadioWanted::Wifi => RadioKind::WiFi,
            RadioWanted::Bluetooth => RadioKind::Bluetooth,
        };
        if Radio::RequestAccessAsync().ok()?.get().ok()? != RadioAccessStatus::Allowed {
            return Some(false);
        }
        let radios = Radio::GetRadiosAsync().ok()?.get().ok()?;
        let radio = radios.into_iter().find(|r| r.Kind().ok() == Some(kind))?;
        let state = if on { RadioState::On } else { RadioState::Off };
        let status = radio.SetStateAsync(state).ok()?.get().ok()?;
        Some(status == RadioAccessStatus::Allowed)
    })
    .unwrap_or(false)
}

/// The name of the network in use, for the Wi-Fi tile.
pub fn connected_network_name() -> Option<String> {
    use windows::Networking::Connectivity::NetworkInformation;
    let profile = NetworkInformation::GetInternetConnectionProfile().ok()?;
    profile
        .ProfileName()
        .ok()
        .map(|n| n.to_string())
        .filter(|n| !n.is_empty())
}

// --- Now Playing ----------------------------------------------------------------------------

/// A transport command for the current media session.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Transport {
    PlayPause,
    Previous,
    Next,
}

/// What the current media session is playing, `None` when nothing is.
pub fn now_playing() -> Option<NowPlaying> {
    use windows::Media::Control::{
        GlobalSystemMediaTransportControlsSessionManager as Manager,
        GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
    };
    on_mta_thread(Duration::from_millis(1500), || {
        let manager = Manager::RequestAsync().ok()?.get().ok()?;
        let session = manager.GetCurrentSession().ok()?;
        let props = session.TryGetMediaPropertiesAsync().ok()?.get().ok()?;
        let playing = session.GetPlaybackInfo().ok()?.PlaybackStatus().ok()? == Status::Playing;
        let title = props.Title().ok()?.to_string();
        if title.is_empty() {
            return None;
        }
        Some(NowPlaying {
            title,
            artist: props.Artist().ok()?.to_string(),
            playing,
        })
    })
}

/// Send a transport command to the current media session.
pub fn transport(command: Transport) -> bool {
    use windows::Media::Control::GlobalSystemMediaTransportControlsSessionManager as Manager;
    on_mta_thread(Duration::from_secs(2), move || {
        let manager = Manager::RequestAsync().ok()?.get().ok()?;
        let session = manager.GetCurrentSession().ok()?;
        let op = match command {
            Transport::PlayPause => session.TryTogglePlayPauseAsync(),
            Transport::Previous => session.TrySkipPreviousAsync(),
            Transport::Next => session.TrySkipNextAsync(),
        };
        op.ok()?.get().ok()
    })
    .unwrap_or(false)
}

// --- Sound ----------------------------------------------------------------------------------

/// Set the master volume (0.0–1.0) of the default speakers. The caller is in a COM apartment.
pub fn set_volume(level: f32) -> bool {
    endpoint().is_some_and(|e| {
        // SAFETY: a COM call on an interface we hold; an error becomes `false`.
        unsafe {
            e.SetMasterVolumeLevelScalar(level.clamp(0.0, 1.0), std::ptr::null())
                .is_ok()
        }
    })
}

pub fn set_mute(muted: bool) -> bool {
    endpoint().is_some_and(|e| {
        // SAFETY: as above.
        unsafe { e.SetMute(muted, std::ptr::null()).is_ok() }
    })
}

fn endpoint() -> Option<windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume> {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    // SAFETY: plain COM calls; errors become `None`.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    }
}

/// Level (0.0–1.0), mute and the friendly name of the default output.
pub fn volume_and_output() -> Option<(f32, bool, String)> {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    // SAFETY: plain COM calls; errors become `None`.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        let volume: windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume =
            device.Activate(CLSCTX_ALL, None).ok()?;
        let level = volume.GetMasterVolumeLevelScalar().ok()?;
        let muted = volume.GetMute().ok()?.as_bool();
        Some((
            level,
            muted,
            friendly_name(&device).unwrap_or_else(|| "Speakers".into()),
        ))
    }
}

fn friendly_name(device: &windows::Win32::Media::Audio::IMMDevice) -> Option<String> {
    use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
    use windows::Win32::System::Com::STGM_READ;
    // SAFETY: the property store and the PROPVARIANT are used and cleared within this block.
    unsafe {
        let store = device.OpenPropertyStore(STGM_READ).ok()?;
        let value = store.GetValue(&PKEY_Device_FriendlyName).ok()?;
        let text = windows::Win32::System::Com::StructuredStorage::PropVariantToStringAlloc(&value)
            .ok()?;
        let name = text.to_string().ok();
        windows::Win32::System::Com::CoTaskMemFree(Some(text.0 as *const core::ffi::c_void));
        name
    }
}

/// Active output devices: `(id, friendly name, is the default)`.
pub fn outputs() -> Vec<(String, String, bool)> {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    // SAFETY: plain COM calls; each failure ends the list early.
    unsafe {
        let Ok(enumerator) =
            CoCreateInstance::<_, IMMDeviceEnumerator>(&MMDeviceEnumerator, None, CLSCTX_ALL)
        else {
            return Vec::new();
        };
        let default_id = enumerator
            .GetDefaultAudioEndpoint(eRender, eConsole)
            .ok()
            .and_then(|d| d.GetId().ok())
            .map(|id| id.to_string().unwrap_or_default());
        let Ok(devices) = enumerator.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE) else {
            return Vec::new();
        };
        let count = devices.GetCount().unwrap_or(0);
        (0..count)
            .filter_map(|i| devices.Item(i).ok())
            .filter_map(|d| {
                let id = d.GetId().ok()?.to_string().ok()?;
                let name = friendly_name(&d).unwrap_or_else(|| id.clone());
                let is_default = default_id.as_deref() == Some(id.as_str());
                Some((id, name, is_default))
            })
            .collect()
    }
}

// --- Per-app volume -------------------------------------------------------------------------

/// A program with an audio session: process id, a name for people, its volume (0.0–1.0).
#[derive(Clone, Debug, PartialEq)]
pub struct AppVolume {
    pub pid: u32,
    pub name: String,
    pub level: f32,
}

fn session_manager() -> Option<windows::Win32::Media::Audio::IAudioSessionManager2> {
    use windows::Win32::Media::Audio::{
        eConsole, eRender, IMMDeviceEnumerator, MMDeviceEnumerator,
    };
    use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
    // SAFETY: plain COM calls; errors become `None`.
    unsafe {
        let enumerator: IMMDeviceEnumerator =
            CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL).ok()?;
        let device = enumerator.GetDefaultAudioEndpoint(eRender, eConsole).ok()?;
        device.Activate(CLSCTX_ALL, None).ok()
    }
}

/// The file name (without `.exe`) of the program with this process id.
fn program_name_of(pid: u32) -> Option<String> {
    use windows_sys::Win32::Foundation::CloseHandle;
    use windows_sys::Win32::System::Threading::{
        OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
    };
    // SAFETY: the process handle is closed after use; the buffer length is read back.
    unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let mut buf = vec![0u16; 1024];
        let mut len = buf.len() as u32;
        let ok = QueryFullProcessImageNameW(process, 0, buf.as_mut_ptr(), &mut len) != 0;
        CloseHandle(process);
        ok.then(|| {
            macoz_core::tray_items::program_name(&String::from_utf16_lossy(&buf[..len as usize]))
        })
    }
}

/// Programs that have an audio session on the default output (so ones that are silent right
/// now but have played are listed too, as in Windows' own volume mixer).
pub fn app_volumes() -> Vec<AppVolume> {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{IAudioSessionControl2, ISimpleAudioVolume};
    let Some(manager) = session_manager() else {
        return Vec::new();
    };
    let mut out: Vec<AppVolume> = Vec::new();
    // SAFETY: COM calls on interfaces we hold; any failing session is skipped.
    unsafe {
        let Ok(sessions) = manager.GetSessionEnumerator() else {
            return out;
        };
        for i in 0..sessions.GetCount().unwrap_or(0) {
            let Ok(control) = sessions.GetSession(i) else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            let pid = control2.GetProcessId().unwrap_or(0);
            if pid == 0 {
                continue; // the system-sounds session
            }
            let Ok(volume) = control.cast::<ISimpleAudioVolume>() else {
                continue;
            };
            let level = volume.GetMasterVolume().unwrap_or(1.0);
            let name = program_name_of(pid).unwrap_or_else(|| format!("Process {pid}"));
            if !out.iter().any(|a| a.pid == pid) {
                out.push(AppVolume { pid, name, level });
            }
        }
    }
    out.sort_by_key(|a| a.name.to_lowercase());
    out
}

/// Set one program's volume.
pub fn set_app_volume(pid: u32, level: f32) -> bool {
    use windows::core::Interface;
    use windows::Win32::Media::Audio::{IAudioSessionControl2, ISimpleAudioVolume};
    let Some(manager) = session_manager() else {
        return false;
    };
    let mut done = false;
    // SAFETY: COM calls on interfaces we hold; failing sessions are skipped.
    unsafe {
        let Ok(sessions) = manager.GetSessionEnumerator() else {
            return false;
        };
        for i in 0..sessions.GetCount().unwrap_or(0) {
            let Ok(control) = sessions.GetSession(i) else {
                continue;
            };
            let Ok(control2) = control.cast::<IAudioSessionControl2>() else {
                continue;
            };
            if control2.GetProcessId().unwrap_or(0) != pid {
                continue;
            }
            if let Ok(volume) = control.cast::<ISimpleAudioVolume>() {
                done |= volume
                    .SetMasterVolume(level.clamp(0.0, 1.0), std::ptr::null())
                    .is_ok();
            }
        }
    }
    done
}

// --- Brightness -----------------------------------------------------------------------------

/// Brightness 0.0–1.0 of the display the panel is on, or `None` where it cannot be controlled
/// (most desktops with external monitors that do not answer DDC/CI). Tries the laptop panel
/// (WMI) first, then the monitor over DDC/CI.
pub fn brightness() -> Option<f32> {
    wmi_brightness().or_else(ddc_brightness)
}

pub fn set_brightness(level: f32) -> bool {
    let level = level.clamp(0.0, 1.0);
    if wmi_brightness().is_some() {
        return wmi_set_brightness(level);
    }
    ddc_set_brightness(level)
}

fn primary_monitor_handle() -> windows_sys::Win32::Graphics::Gdi::HMONITOR {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromPoint, MONITOR_DEFAULTTOPRIMARY};
    // SAFETY: plain value call.
    unsafe { MonitorFromPoint(POINT { x: 0, y: 0 }, MONITOR_DEFAULTTOPRIMARY) }
}

/// Run `f` with the first physical monitor of the primary display, then release it.
fn with_physical_monitor<T>(f: impl FnOnce(isize) -> Option<T>) -> Option<T> {
    use windows_sys::Win32::Devices::Display::{
        DestroyPhysicalMonitors, GetNumberOfPhysicalMonitorsFromHMONITOR,
        GetPhysicalMonitorsFromHMONITOR, PHYSICAL_MONITOR,
    };
    // SAFETY: the array has the length Windows asked for and is destroyed after use.
    unsafe {
        let monitor = primary_monitor_handle();
        let mut count = 0u32;
        if GetNumberOfPhysicalMonitorsFromHMONITOR(monitor, &mut count) == 0 || count == 0 {
            return None;
        }
        let mut monitors: Vec<PHYSICAL_MONITOR> = vec![std::mem::zeroed(); count as usize];
        if GetPhysicalMonitorsFromHMONITOR(monitor, count, monitors.as_mut_ptr()) == 0 {
            return None;
        }
        let result = f(monitors[0].hPhysicalMonitor as isize);
        DestroyPhysicalMonitors(count, monitors.as_ptr());
        result
    }
}

fn ddc_brightness() -> Option<f32> {
    use windows_sys::Win32::Devices::Display::GetMonitorBrightness;
    with_physical_monitor(|handle| {
        let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
        // SAFETY: out-parameters are locals; a monitor that does not speak DDC/CI returns 0.
        let ok = unsafe { GetMonitorBrightness(handle as _, &mut min, &mut cur, &mut max) } != 0;
        (ok && max > min).then(|| (cur.saturating_sub(min)) as f32 / (max - min) as f32)
    })
}

fn ddc_set_brightness(level: f32) -> bool {
    use windows_sys::Win32::Devices::Display::{GetMonitorBrightness, SetMonitorBrightness};
    with_physical_monitor(|handle| {
        let (mut min, mut cur, mut max) = (0u32, 0u32, 0u32);
        // SAFETY: as above.
        unsafe {
            if GetMonitorBrightness(handle as _, &mut min, &mut cur, &mut max) == 0 || max <= min {
                return None;
            }
            let target = min + ((max - min) as f32 * level).round() as u32;
            Some(SetMonitorBrightness(handle as _, target) != 0)
        }
    })
    .unwrap_or(false)
}

/// Laptop panel brightness through WMI (`root\wmi`): the class exists only on internal panels.
fn wmi_brightness() -> Option<f32> {
    wmi::query_brightness()
}

fn wmi_set_brightness(level: f32) -> bool {
    wmi::set_brightness(level)
}

mod wmi {
    use windows::core::{BSTR, PCWSTR};
    use windows::Win32::System::Com::{
        CoCreateInstance, CoSetProxyBlanket, CLSCTX_INPROC_SERVER, EOAC_NONE,
        RPC_C_AUTHN_LEVEL_CALL, RPC_C_IMP_LEVEL_IMPERSONATE,
    };
    use windows::Win32::System::Rpc::{RPC_C_AUTHN_WINNT, RPC_C_AUTHZ_NONE};
    use windows::Win32::System::Variant::{VariantClear, VARIANT, VT_I4, VT_UI1};
    use windows::Win32::System::Wmi::{
        IWbemLocator, IWbemServices, WbemLocator, WBEM_FLAG_FORWARD_ONLY,
        WBEM_FLAG_RETURN_IMMEDIATELY, WBEM_INFINITE,
    };

    fn connect() -> Option<IWbemServices> {
        // SAFETY: COM calls on interfaces we hold; any failure ends the attempt.
        unsafe {
            let locator: IWbemLocator =
                CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER).ok()?;
            let services = locator
                .ConnectServer(
                    &BSTR::from(r"ROOT\WMI"),
                    &BSTR::new(),
                    &BSTR::new(),
                    &BSTR::new(),
                    0,
                    &BSTR::new(),
                    None,
                )
                .ok()?;
            CoSetProxyBlanket(
                &services,
                RPC_C_AUTHN_WINNT,
                RPC_C_AUTHZ_NONE,
                PCWSTR::null(),
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )
            .ok()?;
            Some(services)
        }
    }

    pub fn query_brightness() -> Option<f32> {
        let services = connect()?;
        // SAFETY: the enumerator and objects are COM interfaces we hold; the VARIANT is cleared.
        unsafe {
            let rows = services
                .ExecQuery(
                    &BSTR::from("WQL"),
                    &BSTR::from(
                        "SELECT CurrentBrightness FROM WmiMonitorBrightness WHERE Active = TRUE",
                    ),
                    WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                    None,
                )
                .ok()?;
            let mut objects = [None];
            let mut returned = 0u32;
            rows.Next(WBEM_INFINITE, &mut objects, &mut returned)
                .ok()
                .ok()?;
            let object = objects[0].take()?;
            let mut value = VARIANT::default();
            object
                .Get(
                    windows::core::w!("CurrentBrightness"),
                    0,
                    &mut value,
                    None,
                    None,
                )
                .ok()?;
            let percent = if value.Anonymous.Anonymous.vt == VT_UI1 {
                value.Anonymous.Anonymous.Anonymous.bVal as f32
            } else if value.Anonymous.Anonymous.vt == VT_I4 {
                value.Anonymous.Anonymous.Anonymous.lVal as f32
            } else {
                let _ = VariantClear(&mut value);
                return None;
            };
            let _ = VariantClear(&mut value);
            Some((percent / 100.0).clamp(0.0, 1.0))
        }
    }

    pub fn set_brightness(level: f32) -> bool {
        let Some(services) = connect() else {
            return false;
        };
        // SAFETY: COM calls on interfaces we hold; failures return false.
        unsafe {
            let class = BSTR::from("WmiMonitorBrightnessMethods");
            let Ok(rows) = services.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessMethods WHERE Active = TRUE"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            ) else {
                return false;
            };
            let mut objects = [None];
            let mut returned = 0u32;
            if rows
                .Next(WBEM_INFINITE, &mut objects, &mut returned)
                .ok()
                .is_err()
            {
                return false;
            }
            let Some(object) = objects[0].take() else {
                return false;
            };
            let mut path = VARIANT::default();
            if object
                .Get(windows::core::w!("__PATH"), 0, &mut path, None, None)
                .is_err()
            {
                return false;
            }
            let path_text = path.Anonymous.Anonymous.Anonymous.bstrVal.to_string();
            let _ = VariantClear(&mut path);
            // Fetch the class to build the method's input parameters.
            let mut class_ptr = None;
            if services
                .GetObject(&class, Default::default(), None, Some(&mut class_ptr), None)
                .is_err()
            {
                return false;
            }
            let Some(class_obj) = class_ptr else {
                return false;
            };
            let mut input_def = None;
            if class_obj
                .GetMethod(
                    windows::core::w!("WmiSetBrightness"),
                    0,
                    &mut input_def,
                    &mut None,
                )
                .is_err()
            {
                return false;
            }
            let Some(def) = input_def else { return false };
            let Ok(input) = def.SpawnInstance(0) else {
                return false;
            };
            let timeout = VARIANT::from(1i32);
            let brightness = VARIANT::from((level * 100.0).round() as u8);
            if input
                .Put(windows::core::w!("Timeout"), 0, &timeout, 0)
                .is_err()
                || input
                    .Put(windows::core::w!("Brightness"), 0, &brightness, 0)
                    .is_err()
            {
                return false;
            }
            services
                .ExecMethod(
                    &BSTR::from(path_text),
                    &BSTR::from("WmiSetBrightness"),
                    Default::default(),
                    None,
                    &input,
                    None,
                    None,
                )
                .is_ok()
        }
    }
}

// --- Wi-Fi networks and Bluetooth devices ----------------------------------------------------

/// Networks in range: `(name, bars 0–5, secured, connected)`, strongest first.
pub fn wifi_networks() -> Vec<(String, u8, bool, bool)> {
    use windows::Devices::WiFi::{WiFiAccessStatus, WiFiAdapter};
    on_mta_thread(Duration::from_secs(6), || {
        if WiFiAdapter::RequestAccessAsync().ok()?.get().ok()? != WiFiAccessStatus::Allowed {
            return None;
        }
        let adapters = WiFiAdapter::FindAllAdaptersAsync().ok()?.get().ok()?;
        let adapter = adapters.into_iter().next()?;
        adapter.ScanAsync().ok()?.get().ok()?;
        let connected = connected_network_name();
        let mut list: Vec<(String, u8, bool, bool)> = adapter
            .NetworkReport()
            .ok()?
            .AvailableNetworks()
            .ok()?
            .into_iter()
            .filter_map(|n| {
                let ssid = n.Ssid().ok()?.to_string();
                (!ssid.is_empty()).then(|| {
                    let bars = n.SignalBars().unwrap_or(0);
                    let secured = n
                        .SecuritySettings()
                        .and_then(|s| s.NetworkAuthenticationType())
                        != Ok(
                            windows::Networking::Connectivity::NetworkAuthenticationType::Open80211,
                        );
                    let is_connected = connected.as_deref() == Some(ssid.as_str());
                    (ssid, bars, secured, is_connected)
                })
            })
            .collect();
        list.sort_by_key(|(_, bars, _, connected)| (!*connected, std::cmp::Reverse(*bars)));
        list.dedup_by(|a, b| a.0 == b.0);
        Some(list)
    })
    .unwrap_or_default()
}

/// Paired Bluetooth devices by name.
pub fn bluetooth_devices() -> Vec<String> {
    use windows::Devices::Bluetooth::BluetoothDevice;
    use windows::Devices::Enumeration::DeviceInformation;
    on_mta_thread(Duration::from_secs(3), || {
        let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true).ok()?;
        let found = DeviceInformation::FindAllAsyncAqsFilter(&selector)
            .ok()?
            .get()
            .ok()?;
        let mut names: Vec<String> = found
            .into_iter()
            .filter_map(|d| d.Name().ok())
            .map(|n| n.to_string())
            .filter(|n| !n.is_empty())
            .collect();
        names.sort();
        names.dedup();
        Some(names)
    })
    .unwrap_or_default()
}

// --- Widget data ------------------------------------------------------------------------------

/// Paired Bluetooth devices with a known battery level: `(name, percent)`. Windows keeps the level
/// in the device's `BatteryLifePercent` property for devices that report it (many BLE mice,
/// keyboards, headphones); a device that does not report it is listed with `None`, so the widget
/// can say "unknown" instead of hiding it (classic headsets, by design).
pub fn peripheral_batteries() -> Vec<(String, Option<u8>)> {
    use windows::core::{Interface, HSTRING};
    use windows::Devices::Bluetooth::BluetoothDevice;
    use windows::Devices::Enumeration::DeviceInformation;
    use windows::Foundation::IPropertyValue;
    on_mta_thread(Duration::from_secs(4), || {
        let selector = BluetoothDevice::GetDeviceSelectorFromPairingState(true).ok()?;
        let key = HSTRING::from("{104EA319-6EE2-4701-BD47-8DDBF425BBE5} 2");
        let wanted: windows_collections::IIterable<HSTRING> = vec![key.clone()].into();
        let found =
            DeviceInformation::FindAllAsyncAqsFilterAndAdditionalProperties(&selector, &wanted)
                .ok()?
                .get()
                .ok()?;
        let mut out: Vec<(String, Option<u8>)> = Vec::new();
        for d in found {
            let name = d.Name().ok()?.to_string();
            let level = d
                .Properties()
                .ok()
                .and_then(|p| p.Lookup(&key).ok())
                .and_then(|v| v.cast::<IPropertyValue>().ok())
                .and_then(|v| v.GetUInt8().ok());
            if !name.is_empty() && !out.iter().any(|(n, _)| *n == name) {
                out.push((name, level));
            }
        }
        out.sort();
        Some(out)
    })
    .unwrap_or_default()
}

/// The PC's rough position (rounded to 0.1°), if Windows location is on and allows it. Used only
/// when the user asks the Weather widget to use their location.
pub fn coarse_location() -> Option<(f64, f64)> {
    use windows::Devices::Geolocation::{GeolocationAccessStatus, Geolocator, PositionAccuracy};
    on_mta_thread(Duration::from_secs(15), || {
        if Geolocator::RequestAccessAsync().ok()?.get().ok()? != GeolocationAccessStatus::Allowed {
            return None;
        }
        let locator = Geolocator::new().ok()?;
        locator.SetDesiredAccuracy(PositionAccuracy::Default).ok()?;
        let position = locator.GetGeopositionAsync().ok()?.get().ok()?;
        let point = position.Coordinate().ok()?.Point().ok()?.Position().ok()?;
        let round = |v: f64| (v * 10.0).round() / 10.0;
        Some((round(point.Latitude), round(point.Longitude)))
    })
}

/// Fetch a URL as text (HTTPS GET), for the weather forecast only.
///
/// Uses `curl.exe`, which ships in System32 on every Windows 11: the WinRT `HttpClient` failed
/// with `0x80072F8F` (a TLS "security problem") from the packaged panels process on a machine
/// where `curl.exe` and the browser reach the same host (`knowledge.md` #38). The window is
/// hidden, the wait is bounded, and only the URL (rounded coordinates) is passed.
pub fn http_get(url: &str) -> Option<String> {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    let curl = std::path::Path::new(&windir)
        .join("System32")
        .join("curl.exe");
    let out = std::process::Command::new(curl)
        .args([
            "--silent",
            "--show-error",
            "--fail",
            "--max-time",
            "10",
            url,
        ])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .map_err(|err| tracing::warn!(error = %err, "could not run curl.exe"))
        .ok()?;
    if !out.status.success() {
        tracing::warn!(stderr = %String::from_utf8_lossy(&out.stderr).trim(), "HTTP request failed");
        return None;
    }
    String::from_utf8(out.stdout).ok()
}
