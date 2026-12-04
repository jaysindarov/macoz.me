//! Native popup menus for Macoz surfaces (the dock's right-click menu).
//!
//! Windows 11 draws these rounded and themed; a custom-drawn menu waits for the menu bar's
//! text stack (`knowledge.md` #28).

use std::ptr::null;

use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CreatePopupMenu, DestroyMenu, GetForegroundWindow, PostMessageW,
    SetForegroundWindow, TrackPopupMenu, MF_CHECKED, MF_GRAYED, MF_SEPARATOR, MF_STRING,
    TPM_BOTTOMALIGN, TPM_CENTERALIGN, TPM_LEFTALIGN, TPM_RETURNCMD, TPM_RIGHTBUTTON, TPM_TOPALIGN,
    WM_NULL,
};

use crate::handle::OwnedWindow;
use crate::wide::to_wide;

/// One line of a popup menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuEntry {
    Item {
        text: String,
        checked: bool,
        enabled: bool,
    },
    Separator,
}

/// Show `entries` centred on `x` with the menu's bottom edge at `y` (screen pixels), and
/// return the index of the chosen entry, or `None` if the menu was dismissed.
///
/// Blocks in a modal loop until the menu closes. The owner is made foreground for the
/// duration (Windows only dismisses the menu on an outside click for the foreground window),
/// and focus goes back to whatever had it before, so a dismissed menu changes nothing.
pub fn popup(owner: &impl OwnedWindow, entries: &[MenuEntry], x: i32, y: i32) -> Option<usize> {
    popup_placed(owner, entries, x, y, Placement::AboveCentered)
}

/// Where a menu opens relative to the point it is given.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Placement {
    /// Centred on `x`, its bottom edge at `y`: a menu opening upward from the dock.
    AboveCentered,
    /// Its left edge at `x`, its top edge at `y`: a menu hanging from the menu bar.
    BelowLeft,
}

/// `popup` with a choice of where the menu opens.
pub fn popup_placed(
    owner: &impl OwnedWindow,
    entries: &[MenuEntry],
    x: i32,
    y: i32,
    placement: Placement,
) -> Option<usize> {
    let hwnd = owner.raw_hwnd().0;
    // SAFETY: the menu handle is created and destroyed here; every string buffer outlives
    // the `AppendMenuW` call that copies it; stale window handles make calls fail harmlessly.
    unsafe {
        let menu = CreatePopupMenu();
        if menu.is_null() {
            return None;
        }
        for (i, entry) in entries.iter().enumerate() {
            match entry {
                MenuEntry::Separator => {
                    AppendMenuW(menu, MF_SEPARATOR, 0, null());
                }
                MenuEntry::Item {
                    text,
                    checked,
                    enabled,
                } => {
                    let mut flags = MF_STRING;
                    if *checked {
                        flags |= MF_CHECKED;
                    }
                    if !*enabled {
                        flags |= MF_GRAYED;
                    }
                    let wide = to_wide(text);
                    // Ids start at 1: TrackPopupMenu returns 0 for "nothing chosen".
                    AppendMenuW(menu, flags, i + 1, wide.as_ptr());
                }
            }
        }

        let previous = GetForegroundWindow();
        SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(
            menu,
            TPM_RIGHTBUTTON
                | TPM_RETURNCMD
                | match placement {
                    Placement::AboveCentered => TPM_CENTERALIGN | TPM_BOTTOMALIGN,
                    Placement::BelowLeft => TPM_LEFTALIGN | TPM_TOPALIGN,
                },
            x,
            y,
            0,
            hwnd,
            null(),
        );
        // Documented companion to SetForegroundWindow + TrackPopupMenu: makes the next
        // outside click dismiss a later menu instead of needing two.
        PostMessageW(hwnd, WM_NULL, 0, 0);
        DestroyMenu(menu);
        if !previous.is_null() && previous != hwnd {
            SetForegroundWindow(previous);
        }
        (cmd > 0).then(|| cmd as usize - 1)
    }
}
