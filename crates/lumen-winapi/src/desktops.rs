//! Virtual desktops through the public surface only (`lumen_core::spaces`).
//!
//! - the list and the current desktop: `HKCU\...\Explorer\VirtualDesktops`
//! - which desktop a window is on: the documented `IVirtualDesktopManager`
//! - switching, adding, removing: the documented Ctrl+Win shortcuts, sent as input
//!
//! Nothing here touches Windows' private virtual-desktop interface, so a Windows update cannot
//! break it by moving a vtable. Moving other programs' windows *needs* that interface and is
//! therefore not offered (`lumen_core::spaces::Support::Basic`).

use lumen_core::spaces::{self, DesktopId, Support};
use lumen_core::window::WindowId;
use windows::core::GUID;
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_ALL};
use windows::Win32::UI::Shell::{IVirtualDesktopManager, VirtualDesktopManager};

use crate::registry::{self, Root};

const KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\VirtualDesktops";

/// Every desktop, in order.
pub fn list() -> Vec<DesktopId> {
    registry::read_binary(Root::CurrentUser, KEY, "VirtualDesktopIDs")
        .map(|b| spaces::parse_ids(&b))
        .unwrap_or_default()
}

/// Desktops Windows knows about, in no particular order (`Desktops\{guid}` subkeys).
pub fn unordered_count() -> usize {
    registry::subkey_count(Root::CurrentUser, &format!("{KEY}\\Desktops"))
}

/// Index of the desktop in front. With a single desktop Windows may not write the keys at
/// all, so a missing list means "one desktop, index 0".
pub fn current_index() -> usize {
    let all = list();
    registry::read_binary(Root::CurrentUser, KEY, "CurrentVirtualDesktop")
        .and_then(|cur| spaces::index_of(&all, &cur))
        .unwrap_or(0)
}

/// How many desktops there are (at least one).
pub fn count() -> usize {
    list().len().max(1)
}

/// What this PC can do. Needs a COM apartment on the calling thread for the window lookup.
pub fn support() -> Support {
    let manager: windows::core::Result<IVirtualDesktopManager> =
        // SAFETY: plain COM activation; the apartment is the caller's.
        unsafe { CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL) };
    if manager.is_err() {
        return Support::None;
    }
    // Windows 11 24H2 does not write the ordered `VirtualDesktopIDs` list that older builds do
    // (seen on the test VM: only unordered `Desktops\{guid}` keys). With more than one desktop
    // and no ordered list, "which index am I on / how many presses to reach N" cannot be
    // answered from public data, so Spaces switches off instead of guessing.
    if list().is_empty() && unordered_count() > 1 {
        return Support::None;
    }
    Support::Basic
}

/// The desktop a window is on, as an index into [`list`]. `None` for windows that are on every
/// desktop, or when the lookup fails.
pub fn window_desktop(id: WindowId) -> Option<usize> {
    // SAFETY: COM calls on an interface we created; a stale HWND returns an error.
    let guid: GUID = unsafe {
        let manager: IVirtualDesktopManager =
            CoCreateInstance(&VirtualDesktopManager, None, CLSCTX_ALL).ok()?;
        manager.GetWindowDesktopId(HWND(id.0 as *mut _)).ok()?
    };
    let want = guid_bytes(&guid);
    list().iter().position(|d| d.0 == want)
}

fn guid_bytes(g: &GUID) -> [u8; 16] {
    let mut b = [0u8; 16];
    b[0..4].copy_from_slice(&g.data1.to_le_bytes());
    b[4..6].copy_from_slice(&g.data2.to_le_bytes());
    b[6..8].copy_from_slice(&g.data3.to_le_bytes());
    b[8..16].copy_from_slice(&g.data4);
    b
}

/// Go to desktop `target` by pressing Ctrl+Win+Right/Left the right number of times.
pub fn switch_to(target: usize) {
    let (right, presses) = spaces::switch_presses(current_index(), target);
    for _ in 0..presses {
        chord(if right { VK_RIGHT } else { VK_LEFT });
    }
}

/// Add a desktop and go to it (Ctrl+Win+D).
pub fn add() {
    chord(b'D' as u16);
}

const VK_LEFT: u16 = 0x25;
const VK_RIGHT: u16 = 0x27;

/// Press Ctrl+Win+`key`.
fn chord(key: u16) {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        SendInput, INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, VK_CONTROL, VK_LWIN,
    };
    let key_event = |vk: u16, up: bool| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: vk,
                wScan: 0,
                dwFlags: if up { KEYEVENTF_KEYUP } else { 0 },
                time: 0,
                dwExtraInfo: 0,
            },
        },
    };
    let seq = [
        key_event(VK_CONTROL, false),
        key_event(VK_LWIN, false),
        key_event(key, false),
        key_event(key, true),
        key_event(VK_LWIN, true),
        key_event(VK_CONTROL, true),
    ];
    // SAFETY: `seq` is a live array of fully initialised INPUT structs.
    unsafe {
        SendInput(
            seq.len() as u32,
            seq.as_ptr(),
            std::mem::size_of::<INPUT>() as i32,
        );
    }
    // The shortcut animates; two quick ones in a row would be dropped.
    std::thread::sleep(std::time::Duration::from_millis(350));
}
