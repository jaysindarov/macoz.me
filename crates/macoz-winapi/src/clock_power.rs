//! Local time, the 12/24-hour setting and battery state, for the menu bar.

use macoz_core::menubar::{battery_from_status, Battery, LocalTime};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
use windows_sys::Win32::System::SystemInformation::GetLocalTime;

/// The current local time.
pub fn local_now() -> LocalTime {
    // SAFETY: `GetLocalTime` fills a plain struct we own.
    let t = unsafe {
        let mut t = std::mem::zeroed();
        GetLocalTime(&mut t);
        t
    };
    LocalTime {
        year: t.wYear,
        month: t.wMonth as u8,
        day: t.wDay as u8,
        weekday: t.wDayOfWeek as u8,
        hour: t.wHour as u8,
        minute: t.wMinute as u8,
        second: t.wSecond as u8,
        millisecond: t.wMilliseconds,
    }
}

/// Whether the user's Windows is set to a 24-hour clock (`Control Panel\International\iTime`:
/// "1" is 24-hour, "0" is 12-hour). Unreadable means 24-hour.
pub fn uses_24h() -> bool {
    crate::registry::read_string(
        crate::registry::Root::CurrentUser,
        r"Control Panel\International",
        "iTime",
    )
    .map_or(true, |v| v.trim() != "0")
}

/// The battery, or `None` on a PC without one.
pub fn battery() -> Option<Battery> {
    // SAFETY: `status` is a local out-parameter.
    let status: SYSTEM_POWER_STATUS = unsafe {
        let mut s = std::mem::zeroed();
        if GetSystemPowerStatus(&mut s) == 0 {
            return None;
        }
        s
    };
    battery_from_status(
        status.BatteryFlag,
        status.BatteryLifePercent,
        status.ACLineStatus == 1,
    )
}

/// The day the user's week starts on: 0 = Sunday, 1 = Monday. From
/// `Control Panel\International\iFirstDayOfWeek`, where Windows counts 0 = Monday … 6 = Sunday.
/// Unreadable means Monday.
pub fn first_weekday() -> u8 {
    let windows_day = crate::registry::read_string(
        crate::registry::Root::CurrentUser,
        r"Control Panel\International",
        "iFirstDayOfWeek",
    )
    .and_then(|v| v.trim().parse::<u8>().ok())
    .unwrap_or(0);
    (windows_day % 7 + 1) % 7
}
