//! Where the macOS window buttons go on another program's window, and what they hit.
//!
//! Pure geometry, so it is tested on any host. The window manager reads a few facts about the
//! focused window (its visible rectangle, Windows' title-bar rectangle, where its client area
//! starts, where Windows puts its caption buttons) and this module decides:
//!
//! - **Classic** title bars, drawn by Windows outside the client area (Notepad, Paint, most
//!   Win32 programs, consoles): Windows' own buttons are switched off (`WS_SYSMENU` removed),
//!   and the whole title strip is covered by a macOS bar with a centred title and the red,
//!   yellow and green buttons on the left. The bar lets clicks through, so dragging,
//!   double-click-to-zoom and snapping still reach the window.
//! - **Custom** title bars, drawn by the program itself inside its client area (File Explorer
//!   with tabs, browsers, Electron and WinUI apps): the left of that strip is the program's own
//!   content (tabs, back buttons), so it is left alone. Only Windows' three buttons are covered,
//!   and the macOS buttons are drawn in their place.

use crate::geometry::Rect;

/// Radius of one button, logical pixels (macOS: 12 px across).
pub const LIGHT_R: f32 = 6.0;
/// Centre-to-centre distance between buttons, logical pixels (macOS: 20).
pub const SPACING: f32 = 20.0;
/// From the window's left edge to the centre of the red button, logical pixels.
pub const FIRST_CENTRE: f32 = 20.0;
/// Width the three buttons take, with their margins, logical pixels.
pub const GROUP_W: f32 = FIRST_CENTRE + 2.0 * SPACING + LIGHT_R + 8.0;
/// Windows 11 caption button width, logical pixels (used when Windows will not say).
pub const NATIVE_BUTTON_W: f32 = 46.0;

/// One of the three buttons, left to right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Light {
    Close,
    Minimize,
    Zoom,
}

pub const LIGHTS: [Light; 3] = [Light::Close, Light::Minimize, Light::Zoom];

/// How a window's title bar is made, and the screen rectangle the overlay covers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Frame {
    /// Windows draws the title bar: cover all of it (`bar`), buttons on the left.
    Classic { bar: Rect },
    /// The program draws its own: cover Windows' buttons (`buttons`) and draw ours there.
    Custom { buttons: Rect },
    /// The program draws its own title strip, and Macoz replaces all of it (`bar`) with a
    /// macOS title bar: buttons on the left, the name centred, draggable. For programs whose
    /// strip holds nothing a macOS window has (File Explorer's tab row).
    Full { bar: Rect },
}

/// Height of File Explorer's tab row in logical pixels (Windows 11 23H2 to 26H2): what
/// [`Frame::Full`] covers.
pub const EXPLORER_STRIP: f32 = 40.0;

/// Programs whose own title strip is replaced whole by a macOS title bar.
pub fn replaces_strip(program: &str) -> bool {
    program.eq_ignore_ascii_case("explorer.exe")
}

/// The name a macOS title bar shows for a window title: File Explorer's
/// `New folder - File Explorer` becomes `New folder`, as Finder shows only the folder.
pub fn display_title(title: &str, program: &str) -> String {
    if replaces_strip(program) {
        if let Some(i) = title.rfind(" - ") {
            return title[..i].to_string();
        }
    }
    title.to_string()
}

/// What the window manager knows about a window, in physical screen pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Facts {
    /// What the eye sees (`DWMWA_EXTENDED_FRAME_BOUNDS`).
    pub visible: Rect,
    /// Windows' title-bar rectangle (`GetTitleBarInfo`), if it has one.
    pub title_bar: Option<Rect>,
    /// Screen y of the top of the client area.
    pub client_top: i32,
    /// Windows' caption-button area (`DWMWA_CAPTION_BUTTON_BOUNDS`), if it reported one.
    pub buttons: Option<Rect>,
    /// Whether Windows' buttons were switched off (`WS_SYSMENU` removed) on this window.
    pub native_buttons_off: bool,
    /// The program's own title strip is to be replaced whole ([`replaces_strip`]).
    pub replace_strip: bool,
    /// Physical pixels per logical pixel.
    pub scale: f32,
}

/// Decide where the overlay goes, or `None` when this window should be left alone (no title
/// bar, too small, or a shape we do not recognise).
pub fn classify(f: Facts) -> Option<Frame> {
    let s = f.scale.max(0.5);
    let v = f.visible;
    if v.width() < (GROUP_W * 2.5 * s) as i32 || v.height() < (40.0 * s) as i32 {
        return None;
    }
    let tb = f.title_bar?;
    // Windows' idea of where the caption ends; the strip runs from the visible top to there.
    let caption_bottom = tb.bottom.min(v.bottom);
    let strip = caption_bottom - v.top;
    let (min, max) = ((16.0 * s) as i32, (64.0 * s) as i32);
    if !(min..=max).contains(&strip) {
        return None;
    }
    // Classic: the client area starts at or below the caption, so the strip is Windows' own.
    // Only then is covering it safe, and only when Windows' buttons could be switched off
    // (otherwise our bar lets clicks through to buttons nobody can see).
    let classic = f.client_top >= caption_bottom - (2.0 * s) as i32;
    if classic && f.native_buttons_off {
        return Some(Frame::Classic {
            bar: Rect::new(v.left, v.top, v.right, caption_bottom),
        });
    }
    if !classic && f.replace_strip {
        let h = (EXPLORER_STRIP * s).round() as i32;
        return Some(Frame::Full {
            bar: Rect::new(v.left, v.top, v.right, v.top + h),
        });
    }
    let fallback_w = (3.0 * NATIVE_BUTTON_W * s) as i32;
    let buttons = f
        .buttons
        .filter(|b| {
            b.width() >= (60.0 * s) as i32
                && b.width() <= v.width() / 2
                && b.right <= v.right + (2.0 * s) as i32
                && b.right >= v.right - (40.0 * s) as i32
                && b.top >= v.top - (2.0 * s) as i32
                && b.bottom > b.top
        })
        .map(|b| {
            Rect::new(
                b.left,
                v.top,
                b.right.min(v.right),
                b.bottom.max(caption_bottom),
            )
        })
        .unwrap_or_else(|| Rect::new(v.right - fallback_w, v.top, v.right, caption_bottom));
    // Never taller than the strip plus a little: the mask must not eat the program's toolbar.
    let bottom = buttons.bottom.min(caption_bottom + (4.0 * s) as i32);
    Some(Frame::Custom {
        buttons: Rect::new(buttons.left, buttons.top, buttons.right, bottom),
    })
}

/// Centres of the three buttons, in coordinates relative to `area` (the overlay surface that
/// holds them): `area_w` × `area_h` physical pixels. On a classic bar they start at the left as
/// on macOS; on a custom title bar they are right-aligned in the space Windows' buttons left.
pub fn centres(frame_is_classic: bool, area_w: i32, area_h: i32, scale: f32) -> [(f32, f32); 3] {
    let s = scale;
    let cy = area_h as f32 / 2.0;
    let first = if frame_is_classic {
        FIRST_CENTRE * s
    } else {
        let group = 2.0 * SPACING * s;
        // Centred in the covered area, like a group of three that has room to breathe.
        (area_w as f32 - group) / 2.0
    };
    [0, 1, 2].map(|i| (first + i as f32 * SPACING * s, cy))
}

/// Which button a point (relative to the surface) is on. The hit circle is a little larger
/// than the drawn one, as on macOS.
pub fn hit(centres: &[(f32, f32); 3], x: f32, y: f32, scale: f32) -> Option<Light> {
    let r = (LIGHT_R + 3.0) * scale;
    centres
        .iter()
        .zip(LIGHTS)
        .find(|((cx, cy), _)| (x - cx).powi(2) + (y - cy).powi(2) <= r * r)
        .map(|(_, l)| l)
}

/// The width of the classic-bar surface that holds the buttons (from the window's left edge).
pub fn group_width(scale: f32) -> i32 {
    (GROUP_W * scale).ceil() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    fn facts() -> Facts {
        Facts {
            visible: Rect::new(100, 100, 900, 700),
            title_bar: Some(Rect::new(100, 100, 900, 131)),
            client_top: 131,
            buttons: Some(Rect::new(762, 100, 900, 131)),
            native_buttons_off: true,
            replace_strip: false,
            scale: 1.0,
        }
    }

    #[test]
    fn file_explorer_gets_a_whole_macos_title_bar() {
        let f = Facts {
            client_top: 100,
            native_buttons_off: false,
            replace_strip: true,
            ..facts()
        };
        assert_eq!(
            classify(f),
            Some(Frame::Full {
                bar: Rect::new(100, 100, 900, 140)
            })
        );
        assert!(replaces_strip("Explorer.EXE"));
        assert!(!replaces_strip("chrome.exe"));
        assert_eq!(
            display_title("New folder - File Explorer", "explorer.exe"),
            "New folder"
        );
        assert_eq!(display_title("a - b", "notepad.exe"), "a - b");
    }

    #[test]
    fn classic_title_bar_is_covered_whole() {
        assert_eq!(
            classify(facts()),
            Some(Frame::Classic {
                bar: Rect::new(100, 100, 900, 131)
            })
        );
    }

    #[test]
    fn a_menu_bar_below_the_caption_stays_uncovered() {
        // Client starts below a menu bar: the bar still ends at the caption.
        let f = Facts {
            client_top: 151,
            ..facts()
        };
        assert_eq!(
            classify(f),
            Some(Frame::Classic {
                bar: Rect::new(100, 100, 900, 131)
            })
        );
    }

    #[test]
    fn classic_whose_buttons_could_not_be_removed_is_masked_instead() {
        // An elevated program refuses the style change: cover its buttons, not the strip.
        let f = Facts {
            native_buttons_off: false,
            ..facts()
        };
        assert_eq!(
            classify(f),
            Some(Frame::Custom {
                buttons: Rect::new(762, 100, 900, 131)
            })
        );
    }

    #[test]
    fn custom_title_bar_only_covers_the_buttons() {
        // Explorer-style: the client area reaches the top of the window.
        let f = Facts {
            client_top: 100,
            native_buttons_off: false,
            ..facts()
        };
        assert_eq!(
            classify(f),
            Some(Frame::Custom {
                buttons: Rect::new(762, 100, 900, 131)
            })
        );
    }

    #[test]
    fn custom_without_reported_buttons_uses_windows_11_sizes() {
        let f = Facts {
            client_top: 100,
            buttons: None,
            scale: 1.5,
            ..facts()
        };
        assert_eq!(
            classify(f),
            Some(Frame::Custom {
                buttons: Rect::new(900 - 207, 100, 900, 131)
            })
        );
    }

    #[test]
    fn nonsense_button_bounds_are_ignored() {
        let f = Facts {
            client_top: 100,
            buttons: Some(Rect::new(100, 100, 200, 131)), // on the left: not Windows' buttons
            ..facts()
        };
        assert_eq!(
            classify(f),
            Some(Frame::Custom {
                buttons: Rect::new(762, 100, 900, 131)
            })
        );
    }

    #[test]
    fn tiny_or_captionless_windows_are_left_alone() {
        let small = Facts {
            visible: Rect::new(0, 0, 150, 300),
            ..facts()
        };
        assert_eq!(classify(small), None);
        let no_bar = Facts {
            title_bar: None,
            ..facts()
        };
        assert_eq!(classify(no_bar), None);
        let huge = Facts {
            title_bar: Some(Rect::new(100, 100, 900, 300)),
            ..facts()
        };
        assert_eq!(classify(huge), None);
    }

    #[test]
    fn buttons_sit_where_macos_puts_them_and_are_hit() {
        let c = centres(true, 80, 30, 1.0);
        assert_eq!(c[0], (20.0, 15.0));
        assert_eq!(c[2], (60.0, 15.0));
        assert_eq!(hit(&c, 21.0, 16.0, 1.0), Some(Light::Close));
        assert_eq!(hit(&c, 40.0, 15.0, 1.0), Some(Light::Minimize));
        assert_eq!(hit(&c, 66.0, 15.0, 1.0), Some(Light::Zoom));
        assert_eq!(hit(&c, 30.0, 15.0, 1.0), None);
        assert_eq!(hit(&c, 20.0, 2.0, 1.0), None);
    }

    #[test]
    fn custom_buttons_are_centred_in_the_covered_area() {
        let c = centres(false, 138, 32, 1.0);
        assert_eq!(c[0].0, 49.0);
        assert_eq!(c[1].0, 69.0);
        assert_eq!(c[2].0, 89.0);
    }
}
