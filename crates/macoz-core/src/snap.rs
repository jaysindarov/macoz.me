//! Window snapping and tiling (`plan.md` Phase 5), as pure geometry.
//!
//! Everything here works on a monitor's *work area* in physical pixels and knows nothing
//! about Win32, so it is tested on any host. The window-manager process feeds it the work
//! area and the pointer, and applies the rectangle it gives back.

use crate::geometry::Rect;

/// Where a window can be put.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Layout {
    LeftHalf,
    RightHalf,
    TopHalf,
    BottomHalf,
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
    LeftThird,
    CenterThird,
    RightThird,
    LeftTwoThirds,
    RightTwoThirds,
    Center,
    Maximize,
}

/// A command a hotkey can carry out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Command {
    /// Move to a layout. Pressing the same direction again steps through its cycle.
    Snap(Direction),
    Layout(Layout),
    /// Put the window back where it was before the first snap.
    Restore,
    /// Move to the next monitor, keeping the same relative place.
    NextMonitor,
}

/// The four arrow keys. Each has a cycle of layouts (half, then third, then two-thirds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Direction {
    Left,
    Right,
    Up,
    Down,
}

impl Layout {
    /// The rectangle for this layout inside `work`, leaving `gap` pixels between windows
    /// and around the edge. A zero gap tiles exactly.
    pub fn rect(self, work: Rect, gap: i32) -> Rect {
        let w = work.width();
        let h = work.height();
        // Fractions as (x0, y0, x1, y1) in 1/6 units, so thirds and halves share one grid.
        let (x0, y0, x1, y1) = match self {
            Layout::LeftHalf => (0, 0, 3, 6),
            Layout::RightHalf => (3, 0, 6, 6),
            Layout::TopHalf => (0, 0, 6, 3),
            Layout::BottomHalf => (0, 3, 6, 6),
            Layout::TopLeft => (0, 0, 3, 3),
            Layout::TopRight => (3, 0, 6, 3),
            Layout::BottomLeft => (0, 3, 3, 6),
            Layout::BottomRight => (3, 3, 6, 6),
            Layout::LeftThird => (0, 0, 2, 6),
            Layout::CenterThird => (2, 0, 4, 6),
            Layout::RightThird => (4, 0, 6, 6),
            Layout::LeftTwoThirds => (0, 0, 4, 6),
            Layout::RightTwoThirds => (2, 0, 6, 6),
            Layout::Maximize => (0, 0, 6, 6),
            Layout::Center => {
                // 60 % of the area, centred.
                let cw = w * 6 / 10;
                let ch = h * 6 / 10;
                let left = work.left + (w - cw) / 2;
                let top = work.top + (h - ch) / 2;
                return Rect::new(left, top, left + cw, top + ch);
            }
        };
        let at = |v: i32, total: i32| total * v / 6;
        let mut r = Rect::new(
            work.left + at(x0, w),
            work.top + at(y0, h),
            work.left + at(x1, w),
            work.top + at(y1, h),
        );
        if gap > 0 {
            // Half a gap on each inner side and a full gap at the screen edge, so two
            // neighbours end up exactly `gap` apart.
            let inset = |edge_at_screen: bool| if edge_at_screen { gap } else { gap / 2 };
            r.left += inset(x0 == 0);
            r.top += inset(y0 == 0);
            r.right -= inset(x1 == 6);
            r.bottom -= inset(y1 == 6);
        }
        r
    }

    /// Whether the layout covers the whole work area (so it may be a real maximize).
    pub fn is_maximize(self) -> bool {
        self == Layout::Maximize
    }
}

impl Layout {
    /// The name used in config and automations (`left_half`, `maximize`).
    pub fn name(self) -> &'static str {
        match self {
            Layout::LeftHalf => "left_half",
            Layout::RightHalf => "right_half",
            Layout::TopHalf => "top_half",
            Layout::BottomHalf => "bottom_half",
            Layout::TopLeft => "top_left",
            Layout::TopRight => "top_right",
            Layout::BottomLeft => "bottom_left",
            Layout::BottomRight => "bottom_right",
            Layout::LeftThird => "left_third",
            Layout::CenterThird => "center_third",
            Layout::RightThird => "right_third",
            Layout::LeftTwoThirds => "left_two_thirds",
            Layout::RightTwoThirds => "right_two_thirds",
            Layout::Center => "center",
            Layout::Maximize => "maximize",
        }
    }

    pub const ALL: [Layout; 15] = [
        Layout::LeftHalf,
        Layout::RightHalf,
        Layout::TopHalf,
        Layout::BottomHalf,
        Layout::TopLeft,
        Layout::TopRight,
        Layout::BottomLeft,
        Layout::BottomRight,
        Layout::LeftThird,
        Layout::CenterThird,
        Layout::RightThird,
        Layout::LeftTwoThirds,
        Layout::RightTwoThirds,
        Layout::Center,
        Layout::Maximize,
    ];

    pub fn from_name(name: &str) -> Option<Layout> {
        Layout::ALL.into_iter().find(|l| l.name() == name)
    }
}

impl Direction {
    /// The layouts this arrow cycles through, in order.
    pub fn cycle(self) -> &'static [Layout] {
        match self {
            Direction::Left => &[Layout::LeftHalf, Layout::LeftThird, Layout::LeftTwoThirds],
            Direction::Right => &[
                Layout::RightHalf,
                Layout::RightThird,
                Layout::RightTwoThirds,
            ],
            Direction::Up => &[Layout::TopHalf, Layout::Maximize],
            Direction::Down => &[Layout::BottomHalf, Layout::Center],
        }
    }
}

/// The layout a snap command lands on, given where the window is now (`current`, from the
/// last snap, `None` if it was placed by hand). Repeating an arrow steps its cycle; any
/// other starting point begins at the first entry.
pub fn next_in_cycle(direction: Direction, current: Option<Layout>) -> Layout {
    let cycle = direction.cycle();
    match current.and_then(|c| cycle.iter().position(|&l| l == c)) {
        Some(i) => cycle[(i + 1) % cycle.len()],
        None => cycle[0],
    }
}

/// Where a snap from a corner-ish pair of arrows lands: Left then Up is the top-left
/// quarter and so on. `current` is the last layout; `pressed` the new arrow.
pub fn combine(current: Option<Layout>, pressed: Direction) -> Option<Layout> {
    use Direction::*;
    use Layout::*;
    Some(match (current?, pressed) {
        (LeftHalf, Up) | (TopHalf, Left) => TopLeft,
        (LeftHalf, Down) | (BottomHalf, Left) => BottomLeft,
        (RightHalf, Up) | (TopHalf, Right) => TopRight,
        (RightHalf, Down) | (BottomHalf, Right) => BottomRight,
        _ => return None,
    })
}

/// The snap zone under the pointer while a window is dragged, or `None` in the middle.
/// `edge` is how close to the work area's border (in pixels) counts, and corners are
/// `corner` pixels square. The top edge maximizes, as on macOS and Windows.
pub fn zone_at(x: i32, y: i32, work: Rect, edge: i32, corner: i32) -> Option<Layout> {
    if x < work.left - edge
        || x > work.right + edge
        || y < work.top - edge
        || y > work.bottom + edge
    {
        return None;
    }
    let left = x <= work.left + edge;
    let right = x >= work.right - edge;
    let top = y <= work.top + edge;
    let bottom = y >= work.bottom - edge;
    let near_top = y <= work.top + corner;
    let near_bottom = y >= work.bottom - corner;
    let near_left = x <= work.left + corner;
    let near_right = x >= work.right - corner;
    match (left, right, top, bottom) {
        (true, _, _, _) if near_top => Some(Layout::TopLeft),
        (true, _, _, _) if near_bottom => Some(Layout::BottomLeft),
        (true, _, _, _) => Some(Layout::LeftHalf),
        (_, true, _, _) if near_top => Some(Layout::TopRight),
        (_, true, _, _) if near_bottom => Some(Layout::BottomRight),
        (_, true, _, _) => Some(Layout::RightHalf),
        (_, _, true, _) if near_left => Some(Layout::TopLeft),
        (_, _, true, _) if near_right => Some(Layout::TopRight),
        (_, _, true, _) => Some(Layout::Maximize),
        (_, _, _, true) if near_left => Some(Layout::BottomLeft),
        (_, _, _, true) if near_right => Some(Layout::BottomRight),
        _ => None,
    }
}

/// Re-place a rectangle from one monitor's work area onto another's, keeping its relative
/// position and size.
pub fn transfer(rect: Rect, from: Rect, to: Rect) -> Rect {
    let fw = from.width().max(1) as i64;
    let fh = from.height().max(1) as i64;
    let map_x = |v: i32| to.left + ((v - from.left) as i64 * to.width() as i64 / fw) as i32;
    let map_y = |v: i32| to.top + ((v - from.top) as i64 * to.height() as i64 / fh) as i32;
    Rect::new(
        map_x(rect.left),
        map_y(rect.top),
        map_x(rect.right),
        map_y(rect.bottom),
    )
}

/// A hotkey binding: what to run and the text of its key (`ctrl+alt+left`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Binding {
    pub key: String,
    pub command: Command,
}

/// The default bindings. Ctrl+Alt+arrows is what Rectangle uses on macOS, so it is the
/// same under the fingers; the letters are Rectangle's too.
pub fn default_bindings() -> Vec<Binding> {
    let b = |key: &str, command| Binding {
        key: key.to_string(),
        command,
    };
    vec![
        b("ctrl+alt+left", Command::Snap(Direction::Left)),
        b("ctrl+alt+right", Command::Snap(Direction::Right)),
        b("ctrl+alt+up", Command::Snap(Direction::Up)),
        b("ctrl+alt+down", Command::Snap(Direction::Down)),
        b("ctrl+alt+u", Command::Layout(Layout::TopLeft)),
        b("ctrl+alt+i", Command::Layout(Layout::TopRight)),
        b("ctrl+alt+j", Command::Layout(Layout::BottomLeft)),
        b("ctrl+alt+k", Command::Layout(Layout::BottomRight)),
        b("ctrl+alt+d", Command::Layout(Layout::LeftThird)),
        b("ctrl+alt+f", Command::Layout(Layout::CenterThird)),
        b("ctrl+alt+g", Command::Layout(Layout::RightThird)),
        b("ctrl+alt+c", Command::Layout(Layout::Center)),
        b("ctrl+alt+enter", Command::Layout(Layout::Maximize)),
        b("ctrl+alt+backspace", Command::Restore),
        b("ctrl+alt+shift+right", Command::NextMonitor),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORK: Rect = Rect::new(0, 0, 1200, 720);

    #[test]
    fn layout_names_round_trip() {
        for l in Layout::ALL {
            assert_eq!(Layout::from_name(l.name()), Some(l));
        }
        assert_eq!(Layout::from_name("nope"), None);
    }

    #[test]
    fn halves_tile_exactly() {
        let l = Layout::LeftHalf.rect(WORK, 0);
        let r = Layout::RightHalf.rect(WORK, 0);
        assert_eq!(l, Rect::new(0, 0, 600, 720));
        assert_eq!(r, Rect::new(600, 0, 1200, 720));
    }

    #[test]
    fn quarters_and_thirds_cover_the_area() {
        assert_eq!(Layout::TopLeft.rect(WORK, 0), Rect::new(0, 0, 600, 360));
        assert_eq!(
            Layout::BottomRight.rect(WORK, 0),
            Rect::new(600, 360, 1200, 720)
        );
        let a = Layout::LeftThird.rect(WORK, 0);
        let b = Layout::CenterThird.rect(WORK, 0);
        let c = Layout::RightThird.rect(WORK, 0);
        assert_eq!((a.right, b.left, b.right, c.left), (400, 400, 800, 800));
        assert_eq!(Layout::LeftTwoThirds.rect(WORK, 0).right, 800);
        assert_eq!(Layout::RightTwoThirds.rect(WORK, 0).left, 400);
    }

    #[test]
    fn work_area_offset_is_respected() {
        // A work area below a 24 px menu bar and next to a left dock.
        let work = Rect::new(80, 24, 1280, 744);
        assert_eq!(Layout::LeftHalf.rect(work, 0), Rect::new(80, 24, 680, 744));
        assert_eq!(Layout::Maximize.rect(work, 0), work);
    }

    #[test]
    fn gap_leaves_the_same_space_everywhere() {
        let l = Layout::LeftHalf.rect(WORK, 10);
        let r = Layout::RightHalf.rect(WORK, 10);
        assert_eq!(l.left, 10);
        assert_eq!(r.right, 1190);
        assert_eq!(r.left - l.right, 10, "neighbours are one gap apart");
        assert_eq!(l.top, 10);
        assert_eq!(l.bottom, 710);
    }

    #[test]
    fn center_is_sixty_percent() {
        let c = Layout::Center.rect(WORK, 0);
        assert_eq!((c.width(), c.height()), (720, 432));
        assert_eq!((c.left, c.top), (240, 144));
    }

    #[test]
    fn repeated_arrow_steps_the_cycle() {
        let a = next_in_cycle(Direction::Left, None);
        assert_eq!(a, Layout::LeftHalf);
        let b = next_in_cycle(Direction::Left, Some(a));
        assert_eq!(b, Layout::LeftThird);
        let c = next_in_cycle(Direction::Left, Some(b));
        assert_eq!(c, Layout::LeftTwoThirds);
        assert_eq!(next_in_cycle(Direction::Left, Some(c)), Layout::LeftHalf);
        // A different arrow starts its own cycle.
        assert_eq!(next_in_cycle(Direction::Right, Some(c)), Layout::RightHalf);
    }

    #[test]
    fn two_arrows_make_a_quarter() {
        assert_eq!(
            combine(Some(Layout::LeftHalf), Direction::Up),
            Some(Layout::TopLeft)
        );
        assert_eq!(
            combine(Some(Layout::BottomHalf), Direction::Right),
            Some(Layout::BottomRight)
        );
        assert_eq!(combine(Some(Layout::Maximize), Direction::Left), None);
        assert_eq!(combine(None, Direction::Left), None);
    }

    #[test]
    fn drag_zones() {
        let z = |x, y| zone_at(x, y, WORK, 8, 80);
        assert_eq!(z(2, 360), Some(Layout::LeftHalf));
        assert_eq!(z(1198, 360), Some(Layout::RightHalf));
        assert_eq!(z(600, 2), Some(Layout::Maximize));
        assert_eq!(z(2, 2), Some(Layout::TopLeft));
        assert_eq!(z(1198, 2), Some(Layout::TopRight));
        assert_eq!(z(2, 718), Some(Layout::BottomLeft));
        assert_eq!(z(1198, 718), Some(Layout::BottomRight));
        assert_eq!(
            z(40, 2),
            Some(Layout::TopLeft),
            "the top edge near a corner is the quarter"
        );
        assert_eq!(z(600, 360), None);
        assert_eq!(z(600, 715), None, "the bottom edge alone does nothing");
        assert_eq!(z(-500, 360), None, "far outside is another monitor");
    }

    #[test]
    fn moving_between_monitors_keeps_the_relative_place() {
        let from = Rect::new(0, 0, 1200, 720);
        let to = Rect::new(1200, 0, 3600, 1440);
        let moved = transfer(Layout::LeftHalf.rect(from, 0), from, to);
        assert_eq!(moved, Layout::LeftHalf.rect(to, 0));
    }

    #[test]
    fn default_bindings_are_unique_and_parse() {
        let all = default_bindings();
        for (i, a) in all.iter().enumerate() {
            assert!(
                crate::keys::parse_hotkey(&a.key).is_some(),
                "{} should parse",
                a.key
            );
            for b in &all[i + 1..] {
                assert_ne!(a.key, b.key);
            }
        }
    }
}
