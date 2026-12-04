//! Global pointer and key state, for light-dismissing popovers.
//!
//! A popover cannot hold the pointer: Windows grants capture to the foreground window only
//! while no button is down, and Macoz's surfaces are never foreground (they must not steal
//! focus). Instead, while a popover is open, a short timer asks whether a button is down
//! outside it.

use windows_sys::Win32::Foundation::POINT;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON, VK_MBUTTON, VK_RBUTTON,
};
use windows_sys::Win32::UI::WindowsAndMessaging::GetCursorPos;

fn down(vk: u16) -> bool {
    // SAFETY: plain value call. The high bit means "down now"; the low bit means "pressed since
    // the last call", which catches a click shorter than the polling interval. The low bit is
    // documented as unreliable across callers, which is fine here: it can only make a popover
    // close for a click that really happened.
    let state = unsafe { GetAsyncKeyState(i32::from(vk)) };
    state < 0 || state & 1 != 0
}

/// Is any mouse button down, or was one pressed since the last call?
pub fn any_button_down() -> bool {
    down(VK_LBUTTON) || down(VK_RBUTTON) || down(VK_MBUTTON)
}

/// Is Escape down, or was it pressed since the last call?
pub fn escape_down() -> bool {
    down(VK_ESCAPE)
}

/// Keys the panels can be driven with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Key {
    Tab,
    Enter,
    Space,
    Left,
    Right,
    Up,
    Down,
}

/// Was this key pressed since the last call (or is it down)? The panels never take keyboard
/// focus, so keys are read the way Escape is.
pub fn key_pressed(key: Key) -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
        VK_DOWN, VK_LEFT, VK_RETURN, VK_RIGHT, VK_SPACE, VK_TAB, VK_UP,
    };
    down(match key {
        Key::Tab => VK_TAB,
        Key::Enter => VK_RETURN,
        Key::Space => VK_SPACE,
        Key::Left => VK_LEFT,
        Key::Right => VK_RIGHT,
        Key::Up => VK_UP,
        Key::Down => VK_DOWN,
    })
}

/// Is Shift held right now?
pub fn shift_down() -> bool {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::VK_SHIFT;
    // SAFETY: plain value call; the high bit means "down now".
    unsafe { GetAsyncKeyState(i32::from(VK_SHIFT)) < 0 }
}

/// The pointer in screen pixels.
pub fn cursor() -> Option<(i32, i32)> {
    // SAFETY: `p` is a local out-parameter.
    unsafe {
        let mut p: POINT = std::mem::zeroed();
        (GetCursorPos(&mut p) != 0).then_some((p.x, p.y))
    }
}

/// Is this virtual key down right now (physical state, whichever window has focus)?
pub fn key_down(vk: u16) -> bool {
    // SAFETY: plain value call; the high bit means "down now".
    unsafe { GetAsyncKeyState(i32::from(vk)) < 0 }
}
