//! OS capability detection — `knowledge.md` §17.
//!
//! **This module is the only place in the workspace allowed to look at a Windows build
//! number.** Everything else asks `Caps`. There is no `#[cfg]` per Windows version and
//! no separate build per Windows release: one binary per architecture adapts at runtime.
//!
//! Version detection uses `RtlGetVersion` from ntdll, **not** `GetVersionEx` or
//! `VerifyVersionInfo`, which lie to unmanifested processes and report 6.2 forever.

use macoz_core::managed::ManagementSignals;
use tracing::{info, warn};
use windows_sys::Win32::NetworkManagement::NetManagement::{
    NetApiBufferFree, NetGetJoinInformation, NetSetupDomainName,
};
use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

use crate::registry::{self, Root};

/// Windows 11 21H2. Below this the app shows one honest dialog and exits.
pub const MIN_SUPPORTED_BUILD: u32 = 22000;
/// Windows 11 22H2 — where Mica and the modern system backdrops appear.
pub const BUILD_22H2: u32 = 22621;
/// Windows 11 24H2.
pub const BUILD_24H2: u32 = 26100;

const CURRENT_VERSION_KEY: &str = r"SOFTWARE\Microsoft\Windows NT\CurrentVersion";

/// How the notification area is implemented on this build, which decides how status-item
/// mirroring works (Phase 2, `knowledge.md` §15.1.1).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TrayStyle {
    /// 21H2: classic `ToolbarWindow32`, readable `TBBUTTON` structs.
    Classic,
    /// 22H2+: XAML tray, reachable only through UI Automation.
    Xaml,
}

/// Virtual-desktop support. The internal COM interface is undocumented and its CLSIDs
/// change between builds, so support is keyed per build and may simply be absent.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum VdSupport {
    /// A shim is known for this build.
    Shim(u32),
    /// Unknown build — all Spaces UI is hidden rather than guessed at.
    Unsupported,
}

/// Immutable snapshot of what this machine can do. Built once at startup.
#[derive(Clone, Debug)]
pub struct Caps {
    /// Real build number from `RtlGetVersion`.
    pub build: u32,
    /// `build >= MIN_SUPPORTED_BUILD`.
    pub supported: bool,
    /// Mica / `DWMWA_SYSTEMBACKDROP_TYPE` (22H2+).
    pub mica: bool,
    /// `DWMWA_WINDOW_CORNER_PREFERENCE`.
    pub rounded_corners: bool,
    /// `DWMWA_CAPTION_COLOR` / `DWMWA_TEXT_COLOR`, including on foreign windows.
    pub caption_color: bool,
    pub tray_style: TrayStyle,
    pub virtual_desktop: VdSupport,
    /// WebView2 runtime present. Preinstalled on Windows 11, but removable.
    pub webview2: bool,
    /// Precision touchpad present (Phase 5 fills this in from the raw-input device list).
    pub precision_touchpad: bool,
    /// Domain-joined or MDM-managed: Group Policy may block us (`knowledge.md` §17.4).
    pub managed_device: bool,
    /// Display version, e.g. "23H2". Diagnostics only.
    pub display_version: String,
    /// Edition, e.g. "Professional". **Diagnostics only — never branch on this.**
    pub edition: String,
}

impl Caps {
    /// Probe the machine. Cheap; call once at startup and pass the result around.
    pub fn detect() -> Self {
        let build = real_build().unwrap_or_else(|| {
            warn!("RtlGetVersion unavailable, falling back to the registry");
            registry_build().unwrap_or(0)
        });

        let caps = Self {
            build,
            supported: build >= MIN_SUPPORTED_BUILD,
            // TODO(Phase 1): probe these against a real HWND instead of trusting the
            // build number — `DwmSetWindowAttribute` returns E_INVALIDARG where absent.
            mica: build >= BUILD_22H2,
            rounded_corners: build >= MIN_SUPPORTED_BUILD,
            caption_color: build >= MIN_SUPPORTED_BUILD,
            tray_style: if build >= BUILD_22H2 {
                TrayStyle::Xaml
            } else {
                TrayStyle::Classic
            },
            virtual_desktop: VdSupport::Unsupported, // TODO(Phase 5): shim table
            webview2: webview2_present(),
            precision_touchpad: false, // TODO(Phase 5): raw-input device enumeration
            managed_device: managed_device(),
            display_version: registry::read_string(
                Root::LocalMachine,
                CURRENT_VERSION_KEY,
                "DisplayVersion",
            )
            .unwrap_or_default(),
            edition: registry::read_string(Root::LocalMachine, CURRENT_VERSION_KEY, "EditionID")
                .unwrap_or_default(),
        };
        caps.log();
        caps
    }

    fn log(&self) {
        info!(
            build = self.build,
            version = %self.display_version,
            edition = %self.edition,
            mica = self.mica,
            tray = ?self.tray_style,
            webview2 = self.webview2,
            managed = self.managed_device,
            "capabilities"
        );
    }

    /// One line for the "unsupported Windows" dialog and for bug reports.
    pub fn summary(&self) -> String {
        format!(
            "Windows build {} ({} {}), mica={}, tray={:?}, webview2={}, managed={}",
            self.build,
            self.display_version,
            self.edition,
            self.mica,
            self.tray_style,
            self.webview2,
            self.managed_device
        )
    }
}

#[repr(C)]
struct OsVersionInfoW {
    size: u32,
    major: u32,
    minor: u32,
    build: u32,
    platform_id: u32,
    csd_version: [u16; 128],
}

/// The truthful build number, via `ntdll!RtlGetVersion`.
fn real_build() -> Option<u32> {
    unsafe {
        let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
        if ntdll as usize == 0 {
            return None;
        }
        let proc_addr = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast())?;
        let rtl_get_version: unsafe extern "system" fn(*mut OsVersionInfoW) -> i32 =
            std::mem::transmute::<unsafe extern "system" fn() -> isize, _>(proc_addr);

        let mut info: OsVersionInfoW = std::mem::zeroed();
        info.size = std::mem::size_of::<OsVersionInfoW>() as u32;
        if rtl_get_version(&mut info as *mut _) != 0 {
            return None;
        }
        Some(info.build)
    }
}

/// Fallback only. `CurrentBuildNumber` is a string, and it can be stale on upgrades.
fn registry_build() -> Option<u32> {
    registry::read_string(
        Root::LocalMachine,
        CURRENT_VERSION_KEY,
        "CurrentBuildNumber",
    )?
    .trim()
    .parse()
    .ok()
}

/// WebView2 Evergreen runtime. Preinstalled on Windows 11, but users and enterprise
/// images do remove it, and every Tauri surface depends on it.
fn webview2_present() -> bool {
    const CLIENT: &str = r"Microsoft\EdgeUpdate\Clients\{F3017226-FE2A-4295-8BDF-00C3A9A7E4C5}";
    let paths = [
        (
            Root::LocalMachine,
            format!(r"SOFTWARE\WOW6432Node\{CLIENT}"),
        ),
        (Root::LocalMachine, format!(r"SOFTWARE\{CLIENT}")),
        (Root::CurrentUser, format!(r"SOFTWARE\{CLIENT}")),
    ];
    paths.iter().any(|(root, key)| {
        registry::read_string(*root, key, "pv").is_some_and(|v| !v.is_empty() && v != "0.0.0.0")
    })
}

/// Is this machine domain-joined or MDM-enrolled, so that policy may refuse us?
///
/// The decision lives in `macoz_core::managed` (tested with values from a real install);
/// this only gathers the two signals. The earlier subkey-counting heuristic reported every
/// clean Windows 11 install as managed.
fn managed_device() -> bool {
    let signals = ManagementSignals {
        domain_joined: domain_joined(),
        azure_ad_joined: !registry::subkey_names(
            Root::LocalMachine,
            r"SYSTEM\CurrentControlSet\Control\CloudDomainJoin\JoinInfo",
        )
        .is_empty(),
        enrollment_provider_ids: registry::subkey_names(Root::LocalMachine, ENROLLMENTS_KEY)
            .iter()
            .map(|guid| {
                registry::read_string(
                    Root::LocalMachine,
                    &format!(r"{ENROLLMENTS_KEY}\{guid}"),
                    "ProviderID",
                )
                .unwrap_or_default()
            })
            .collect(),
    };
    signals.is_managed()
}

const ENROLLMENTS_KEY: &str = r"SOFTWARE\Microsoft\Enrollments";

/// Active Directory domain membership, from the API rather than the registry.
fn domain_joined() -> bool {
    let mut name: *mut u16 = std::ptr::null_mut();
    let mut status = 0;
    // SAFETY: both out-pointers point at locals; the name buffer is freed below.
    let rc = unsafe { NetGetJoinInformation(std::ptr::null(), &mut name, &mut status) };
    if !name.is_null() {
        // SAFETY: allocated by NetGetJoinInformation, freed exactly once.
        unsafe { NetApiBufferFree(name as *const std::ffi::c_void) };
    }
    rc == 0 && status == NetSetupDomainName
}
