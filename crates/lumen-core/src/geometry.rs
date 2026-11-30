//! Screen geometry and DPI arithmetic — pure maths, no Win32.
//!
//! The appbar placement rules and the logical-to-physical conversion live here so they
//! can be tested without a Windows machine. `lumen-winapi` does the talking to Windows;
//! the arithmetic it uses is all in this module.

/// DPI at 100% scaling. Windows reports scaling as a DPI relative to this.
pub const BASE_DPI: u32 = 96;

/// A rectangle in physical screen pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Rect {
    pub const fn new(left: i32, top: i32, right: i32, bottom: i32) -> Self {
        Self {
            left,
            top,
            right,
            bottom,
        }
    }

    pub fn width(&self) -> i32 {
        self.right - self.left
    }

    pub fn height(&self) -> i32 {
        self.bottom - self.top
    }
}

/// Which screen edge a surface owns. The dock takes bottom/left/right; the menu bar
/// takes top (Phase 2).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    Top,
    Bottom,
    Left,
    Right,
}

impl Edge {
    /// The full-span rectangle a surface of `thickness` wants on this edge of `monitor`,
    /// before Windows has its say.
    pub fn span(self, monitor: Rect, thickness: i32) -> Rect {
        match self {
            Edge::Top => Rect {
                bottom: monitor.top + thickness,
                ..monitor
            },
            Edge::Bottom => Rect {
                top: monitor.bottom - thickness,
                ..monitor
            },
            Edge::Left => Rect {
                right: monitor.left + thickness,
                ..monitor
            },
            Edge::Right => Rect {
                left: monitor.right - thickness,
                ..monitor
            },
        }
    }

    /// Restore `thickness` after Windows has slid a rectangle clear of other appbars.
    /// `ABM_QUERYPOS` moves the bar but does not preserve how thick we asked to be.
    pub fn pin_thickness(self, rect: Rect, thickness: i32) -> Rect {
        match self {
            Edge::Top => Rect {
                bottom: rect.top + thickness,
                ..rect
            },
            Edge::Bottom => Rect {
                top: rect.bottom - thickness,
                ..rect
            },
            Edge::Left => Rect {
                right: rect.left + thickness,
                ..rect
            },
            Edge::Right => Rect {
                left: rect.right - thickness,
                ..rect
            },
        }
    }

    /// Does this edge run horizontally across the screen?
    pub fn is_horizontal(self) -> bool {
        matches!(self, Edge::Top | Edge::Bottom)
    }
}

/// Scale factor from a raw DPI: 1.0 at 96, 1.5 at 144.
pub fn scale_from_dpi(dpi: u32) -> f32 {
    if dpi == 0 {
        return 1.0;
    }
    dpi as f32 / BASE_DPI as f32
}

/// Convert logical pixels to physical pixels.
pub fn to_physical(logical: i32, scale: f32) -> i32 {
    (logical as f32 * scale).round() as i32
}

#[cfg(test)]
mod tests {
    use super::*;

    const MONITOR: Rect = Rect::new(0, 0, 1920, 1080);
    /// A second monitor to the left, as Windows reports it: negative coordinates.
    const LEFT_MONITOR: Rect = Rect::new(-2560, -200, 0, 1240);

    #[test]
    fn bottom_edge_spans_the_width_and_hugs_the_bottom() {
        let rect = Edge::Bottom.span(MONITOR, 72);
        assert_eq!(rect, Rect::new(0, 1008, 1920, 1080));
        assert_eq!(rect.height(), 72);
        assert_eq!(rect.width(), 1920);
    }

    #[test]
    fn left_edge_spans_the_height() {
        assert_eq!(Edge::Left.span(MONITOR, 80), Rect::new(0, 0, 80, 1080));
    }

    #[test]
    fn top_edge_is_the_menu_bar_case() {
        let rect = Edge::Top.span(MONITOR, 26);
        assert_eq!(rect, Rect::new(0, 0, 1920, 26));
    }

    #[test]
    fn negative_monitor_coordinates_work() {
        // A monitor placed left of the primary has negative coordinates; naive
        // arithmetic that assumes an origin at 0 puts the dock off-screen.
        let rect = Edge::Bottom.span(LEFT_MONITOR, 72);
        assert_eq!(rect, Rect::new(-2560, 1168, 0, 1240));
        assert_eq!(rect.height(), 72);
    }

    #[test]
    fn thickness_is_pinned_after_windows_slides_the_bar() {
        // Windows moved us up to make room for the taskbar and squashed us.
        let slid = Rect::new(0, 960, 1920, 1000);
        let pinned = Edge::Bottom.pin_thickness(slid, 72);
        assert_eq!(pinned.height(), 72);
        assert_eq!(pinned.bottom, 1000);
    }

    #[test]
    fn scales_logical_sizes_the_way_windows_does() {
        assert_eq!(to_physical(48, scale_from_dpi(96)), 48);
        assert_eq!(to_physical(48, scale_from_dpi(144)), 72);
        assert_eq!(to_physical(48, scale_from_dpi(120)), 60);
        assert_eq!(to_physical(47, scale_from_dpi(168)), 82);
    }

    #[test]
    fn an_unreadable_dpi_falls_back_to_100_percent() {
        assert_eq!(scale_from_dpi(0), 1.0);
    }
}
