//! Window identity and shell events — plain data, no Win32.
//!
//! These types live here rather than in `macoz-winapi` on purpose: they are what every
//! surface passes around, and keeping them platform-independent means the logic built on
//! them (the window registry, the dock's model) is testable anywhere, not only on
//! Windows.

use serde::{Deserialize, Serialize};

/// A stable, `Send`-able handle to a top-level window.
///
/// Wraps the `HWND` as an integer so no raw pointer escapes `macoz-winapi`
/// (`knowledge.md` §4). It can go stale at any moment: the window may close between
/// being listed and being used, so every use must tolerate failure.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct WindowId(pub isize);

/// What we know about one top-level window.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WindowInfo {
    pub id: WindowId,
    pub title: String,
    pub pid: u32,
    /// Full path to the owning executable, when we are allowed to read it. Elevated
    /// processes refuse us, which is normal and not an error.
    pub executable: Option<String>,
    pub minimized: bool,
}

impl WindowInfo {
    /// Just the file name, for display and for matching a window to a dock item.
    pub fn executable_name(&self) -> Option<&str> {
        self.executable.as_deref()?.rsplit('\\').next()
    }
}

/// A decoded shell-hook notification.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShellEvent {
    Created(WindowId),
    Destroyed(WindowId),
    Activated(Option<WindowId>),
    Redraw(WindowId),
    Other(u32),
}

impl ShellEvent {
    /// Decode a `SHELLHOOK` message. `code` is `wparam`, `handle` is `lparam`.
    pub fn decode(code: u32, handle: isize) -> Self {
        // The high bit marks "rude" variants of the same events; mask it off.
        const HSHELL_HIGHBIT: u32 = 0x8000;
        let id = WindowId(handle);
        match code & !HSHELL_HIGHBIT {
            1 => ShellEvent::Created(id),
            2 => ShellEvent::Destroyed(id),
            4 => ShellEvent::Activated((handle != 0).then_some(id)),
            6 => ShellEvent::Redraw(id),
            other => ShellEvent::Other(other),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_rude_activation_as_activation() {
        assert_eq!(
            ShellEvent::decode(0x8004, 42),
            ShellEvent::Activated(Some(WindowId(42)))
        );
    }

    #[test]
    fn activation_with_no_window_is_a_desktop_focus() {
        assert_eq!(ShellEvent::decode(4, 0), ShellEvent::Activated(None));
    }

    #[test]
    fn unknown_codes_are_reported_rather_than_dropped() {
        assert_eq!(ShellEvent::decode(13, 7), ShellEvent::Other(13));
    }

    #[test]
    fn executable_name_strips_the_windows_path() {
        let window = WindowInfo {
            id: WindowId(1),
            title: "Untitled".into(),
            pid: 10,
            executable: Some(r"C:\Program Files\Thing\thing.exe".into()),
            minimized: false,
        };
        assert_eq!(window.executable_name(), Some("thing.exe"));
    }
}
