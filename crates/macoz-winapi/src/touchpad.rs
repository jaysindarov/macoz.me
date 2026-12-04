//! Precision-touchpad finger positions from raw HID input (`plan.md` Phase 5).
//!
//! Windows precision touchpads send HID reports with a contact count and, per finger, X and Y.
//! `RegisterRawInputDevices` with usage page 0x0D / usage 0x05 delivers them to our window as
//! `WM_INPUT` even when it is not in front (`RIDEV_INPUTSINK`); the window procedure hands each
//! one to [`on_input`], and the process drains the finished [`Frame`]s with [`take_frames`].
//! Only precision touchpads send this; on a PC without one [`available`] is false and nothing
//! is registered. Not an input hook: Windows delivers a copy and the original is untouched.
//!
//! **Not verified on hardware** (the test VM has no touchpad): see `docs/phase1-test-report.md`.

use std::cell::RefCell;
use std::collections::HashMap;

use macoz_core::gesture::Frame;
use windows_sys::Win32::Devices::HumanInterfaceDevice::{
    HidP_GetCaps, HidP_GetSpecificValueCaps, HidP_GetUsageValue, HidP_Input, HIDP_CAPS,
    HIDP_VALUE_CAPS,
};
use windows_sys::Win32::Foundation::HWND;
use windows_sys::Win32::UI::Input::{
    GetRawInputData, GetRawInputDeviceInfoW, GetRawInputDeviceList, RegisterRawInputDevices,
    HRAWINPUT, RAWINPUT, RAWINPUTDEVICE, RAWINPUTDEVICELIST, RAWINPUTHEADER, RIDEV_INPUTSINK,
    RIDI_DEVICEINFO, RIDI_PREPARSEDDATA, RID_INPUT, RIM_TYPEHID,
};

use crate::handle::OwnedWindow;

const PAGE_DIGITIZER: u16 = 0x0D;
const USAGE_TOUCHPAD: u16 = 0x05;
const USAGE_CONTACT_COUNT: u16 = 0x54;
const PAGE_GENERIC: u16 = 0x01;
const USAGE_X: u16 = 0x30;
const USAGE_Y: u16 = 0x31;
const STATUS_SUCCESS: i32 = 0;

/// What we know about one touchpad's report layout.
struct Layout {
    preparsed: Vec<u8>,
    /// (link collection, X max, Y max) for each finger slot.
    fingers: Vec<(u16, f32, f32)>,
}

thread_local! {
    static LAYOUTS: RefCell<HashMap<isize, Option<Layout>>> = RefCell::new(HashMap::new());
    static FRAMES: RefCell<Vec<Frame>> = const { RefCell::new(Vec::new()) };
}

/// Is a precision touchpad connected?
pub fn available() -> bool {
    // SAFETY: the two-call size/fill pattern with a correctly sized buffer.
    unsafe {
        let mut count = 0u32;
        let size = std::mem::size_of::<RAWINPUTDEVICELIST>() as u32;
        if GetRawInputDeviceList(std::ptr::null_mut(), &mut count, size) == u32::MAX || count == 0 {
            return false;
        }
        let mut list = vec![std::mem::zeroed::<RAWINPUTDEVICELIST>(); count as usize];
        let got = GetRawInputDeviceList(list.as_mut_ptr(), &mut count, size);
        if got == u32::MAX {
            return false;
        }
        list.iter().take(got as usize).any(|d| {
            if d.dwType != RIM_TYPEHID {
                return false;
            }
            let mut info: windows_sys::Win32::UI::Input::RID_DEVICE_INFO = std::mem::zeroed();
            info.cbSize = std::mem::size_of_val(&info) as u32;
            let mut len = info.cbSize;
            let r = GetRawInputDeviceInfoW(
                d.hDevice,
                RIDI_DEVICEINFO,
                &mut info as *mut _ as *mut _,
                &mut len,
            );
            r != u32::MAX
                && info.Anonymous.hid.usUsagePage == PAGE_DIGITIZER
                && info.Anonymous.hid.usUsage == USAGE_TOUCHPAD
        })
    }
}

/// Ask Windows to send touchpad reports to `window`.
pub fn register(window: &impl OwnedWindow) -> bool {
    let device = RAWINPUTDEVICE {
        usUsagePage: PAGE_DIGITIZER,
        usUsage: USAGE_TOUCHPAD,
        dwFlags: RIDEV_INPUTSINK,
        hwndTarget: window.raw_hwnd().0,
    };
    // SAFETY: one fully initialised device description.
    unsafe {
        RegisterRawInputDevices(&device, 1, std::mem::size_of::<RAWINPUTDEVICE>() as u32) != 0
    }
}

/// Frames decoded since the last call.
pub fn take_frames() -> Vec<Frame> {
    FRAMES.with(|f| std::mem::take(&mut *f.borrow_mut()))
}

fn layout_of(device: isize) -> Option<()> {
    LAYOUTS.with(|l| {
        let mut map = l.borrow_mut();
        map.entry(device).or_insert_with(|| read_layout(device));
        map.get(&device).and_then(|x| x.as_ref()).map(|_| ())
    })
}

fn read_layout(device: isize) -> Option<Layout> {
    // SAFETY: size query then fill of a buffer we own; HID calls read that buffer.
    unsafe {
        let h = device as *mut core::ffi::c_void;
        let mut len = 0u32;
        GetRawInputDeviceInfoW(h, RIDI_PREPARSEDDATA, std::ptr::null_mut(), &mut len);
        if len == 0 {
            return None;
        }
        let mut preparsed = vec![0u8; len as usize];
        if GetRawInputDeviceInfoW(
            h,
            RIDI_PREPARSEDDATA,
            preparsed.as_mut_ptr() as *mut _,
            &mut len,
        ) == u32::MAX
        {
            return None;
        }
        let pp = preparsed.as_ptr() as isize;
        let mut caps: HIDP_CAPS = std::mem::zeroed();
        if HidP_GetCaps(pp, &mut caps) != STATUS_SUCCESS {
            return None;
        }
        let mut fingers = Vec::new();
        for link in 1..caps.NumberLinkCollectionNodes {
            let max_of = |usage: u16| -> Option<f32> {
                let mut vc: HIDP_VALUE_CAPS = std::mem::zeroed();
                let mut n = 1u16;
                let st = HidP_GetSpecificValueCaps(
                    HidP_Input,
                    PAGE_GENERIC,
                    link,
                    usage,
                    &mut vc,
                    &mut n,
                    pp,
                );
                (st == STATUS_SUCCESS && n > 0 && vc.LogicalMax > 0).then_some(vc.LogicalMax as f32)
            };
            if let (Some(x), Some(y)) = (max_of(USAGE_X), max_of(USAGE_Y)) {
                fingers.push((link, x, y));
            }
        }
        (!fingers.is_empty()).then_some(Layout { preparsed, fingers })
    }
}

/// Called from the window procedure for `WM_INPUT`. `lparam` is the `HRAWINPUT`.
pub(crate) fn on_input(lparam: isize) {
    // SAFETY: standard two-call GetRawInputData; the buffer is sized by the first call and the
    // HID payload is read only within `dwSizeHid * dwCount` bytes.
    unsafe {
        let h = lparam as HRAWINPUT;
        let mut size = 0u32;
        let header = std::mem::size_of::<RAWINPUTHEADER>() as u32;
        if GetRawInputData(h, RID_INPUT, std::ptr::null_mut(), &mut size, header) == u32::MAX
            || size == 0
        {
            return;
        }
        let mut buf = vec![0u64; (size as usize).div_ceil(8)];
        if GetRawInputData(h, RID_INPUT, buf.as_mut_ptr() as *mut _, &mut size, header) == u32::MAX
        {
            return;
        }
        let raw = &*(buf.as_ptr() as *const RAWINPUT);
        if raw.header.dwType != RIM_TYPEHID {
            return;
        }
        let device = raw.header.hDevice as isize;
        if layout_of(device).is_none() {
            return;
        }
        let hid = &raw.data.hid;
        let (report_len, reports) = (hid.dwSizeHid as usize, hid.dwCount as usize);
        let data = hid.bRawData.as_ptr();
        LAYOUTS.with(|l| {
            let map = l.borrow();
            let Some(Some(layout)) = map.get(&device) else {
                return;
            };
            let pp = layout.preparsed.as_ptr() as isize;
            for r in 0..reports {
                let report = data.add(r * report_len);
                let mut count = 0u32;
                if HidP_GetUsageValue(
                    HidP_Input,
                    PAGE_DIGITIZER,
                    0,
                    USAGE_CONTACT_COUNT,
                    &mut count,
                    pp,
                    report,
                    report_len as u32,
                ) != STATUS_SUCCESS
                {
                    continue;
                }
                let mut fingers = Vec::new();
                for (link, xmax, ymax) in layout.fingers.iter().take(count as usize) {
                    let (mut x, mut y) = (0u32, 0u32);
                    let ok = HidP_GetUsageValue(
                        HidP_Input,
                        PAGE_GENERIC,
                        *link,
                        USAGE_X,
                        &mut x,
                        pp,
                        report,
                        report_len as u32,
                    ) == STATUS_SUCCESS
                        && HidP_GetUsageValue(
                            HidP_Input,
                            PAGE_GENERIC,
                            *link,
                            USAGE_Y,
                            &mut y,
                            pp,
                            report,
                            report_len as u32,
                        ) == STATUS_SUCCESS;
                    if ok {
                        fingers.push((
                            (x as f32 / xmax).clamp(0.0, 1.0),
                            (y as f32 / ymax).clamp(0.0, 1.0),
                        ));
                    }
                }
                FRAMES.with(|f| f.borrow_mut().push(Frame { fingers }));
            }
        });
    }
}

#[allow(dead_code)]
fn _hwnd_type(_: HWND) {}
