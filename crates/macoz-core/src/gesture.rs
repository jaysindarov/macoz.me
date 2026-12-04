//! Touchpad gestures and hot corners (`plan.md` Phase 5), as pure state machines.
//!
//! The raw-input reader turns each Windows precision-touchpad report into a [`Frame`] (how
//! many fingers are down and where, 0..1 across the pad). [`Recognizer`] watches the frames and
//! says when a gesture happened. Hot corners work the same way for the pointer.

use crate::geometry::Rect;

/// One report: the fingers touching the pad. Positions are 0.0..=1.0, y down.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    pub fingers: Vec<(f32, f32)>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Gesture {
    ThreeUp,
    ThreeDown,
    ThreeLeft,
    ThreeRight,
    /// Four fingers moving together (Launchpad).
    FourPinch,
    /// Four fingers moving apart.
    FourSpread,
}

/// How far (as a fraction of the pad) fingers must travel before it counts.
const TRAVEL: f32 = 0.18;
/// How far apart the spread must change (fraction of the pad) for a pinch.
const PINCH: f32 = 0.12;

/// Watches frames and reports one gesture per touch.
#[derive(Default)]
pub struct Recognizer {
    start: Option<Start>,
    fired: bool,
}

struct Start {
    count: usize,
    centre: (f32, f32),
    spread: f32,
}

fn centre(f: &[(f32, f32)]) -> (f32, f32) {
    let n = f.len().max(1) as f32;
    (
        f.iter().map(|p| p.0).sum::<f32>() / n,
        f.iter().map(|p| p.1).sum::<f32>() / n,
    )
}

/// Mean distance of the fingers from their centre.
fn spread(f: &[(f32, f32)]) -> f32 {
    let c = centre(f);
    let n = f.len().max(1) as f32;
    f.iter()
        .map(|p| ((p.0 - c.0).powi(2) + (p.1 - c.1).powi(2)).sqrt())
        .sum::<f32>()
        / n
}

impl Recognizer {
    pub fn feed(&mut self, frame: &Frame) -> Option<Gesture> {
        let n = frame.fingers.len();
        if n < 3 {
            // All lifted (or a normal one/two-finger use): ready for the next gesture.
            self.start = None;
            self.fired = false;
            return None;
        }
        let now = Start {
            count: n,
            centre: centre(&frame.fingers),
            spread: spread(&frame.fingers),
        };
        match &self.start {
            // A different finger count starts a fresh attempt.
            Some(s) if s.count != n => {
                if !self.fired {
                    self.start = Some(now);
                }
                return None;
            }
            None => {
                self.start = Some(now);
                return None;
            }
            _ => {}
        }
        if self.fired {
            return None;
        }
        let s = self.start.as_ref()?;
        let (dx, dy) = (now.centre.0 - s.centre.0, now.centre.1 - s.centre.1);
        let ds = now.spread - s.spread;
        let gesture = if n >= 4 && ds.abs() > PINCH && ds.abs() > dx.abs().max(dy.abs()) {
            Some(if ds < 0.0 {
                Gesture::FourPinch
            } else {
                Gesture::FourSpread
            })
        } else if n == 3 {
            if dy.abs() > dx.abs() && dy.abs() > TRAVEL {
                Some(if dy < 0.0 {
                    Gesture::ThreeUp
                } else {
                    Gesture::ThreeDown
                })
            } else if dx.abs() > TRAVEL {
                Some(if dx < 0.0 {
                    Gesture::ThreeLeft
                } else {
                    Gesture::ThreeRight
                })
            } else {
                None
            }
        } else {
            None
        };
        if gesture.is_some() {
            self.fired = true;
        }
        gesture
    }
}

/// A screen corner.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corner {
    TopLeft,
    TopRight,
    BottomLeft,
    BottomRight,
}

/// Which corner the pointer is in (a square of `size` pixels), if any.
pub fn corner_at(x: i32, y: i32, screen: Rect, size: i32) -> Option<Corner> {
    let left = x < screen.left + size;
    let right = x >= screen.right - size;
    let top = y < screen.top + size;
    let bottom = y >= screen.bottom - size;
    match (left, right, top, bottom) {
        (true, _, true, _) => Some(Corner::TopLeft),
        (_, true, true, _) => Some(Corner::TopRight),
        (true, _, _, true) => Some(Corner::BottomLeft),
        (_, true, _, true) => Some(Corner::BottomRight),
        _ => None,
    }
}

/// Fires once when the pointer has rested in a corner for `dwell_ms`, and not again until it
/// leaves. Time is passed in so tests do not sleep.
#[derive(Default)]
pub struct Dwell {
    corner: Option<(Corner, u64)>,
    fired: bool,
}

impl Dwell {
    pub fn feed(&mut self, at: Option<Corner>, now_ms: u64, dwell_ms: u64) -> Option<Corner> {
        match (at, self.corner) {
            (None, _) => {
                self.corner = None;
                self.fired = false;
                None
            }
            (Some(c), Some((old, _))) if c == old => {
                let since = self.corner.map_or(now_ms, |(_, t)| t);
                if !self.fired && now_ms.saturating_sub(since) >= dwell_ms {
                    self.fired = true;
                    Some(c)
                } else {
                    None
                }
            }
            (Some(c), _) => {
                self.corner = Some((c, now_ms));
                self.fired = false;
                None
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fingers(n: usize, cx: f32, cy: f32, spread: f32) -> Frame {
        let pts = [(-1.0, -1.0), (1.0, -1.0), (-1.0, 1.0), (1.0, 1.0)];
        Frame {
            fingers: (0..n)
                .map(|i| (cx + pts[i % 4].0 * spread, cy + pts[i % 4].1 * spread))
                .collect(),
        }
    }

    fn run(r: &mut Recognizer, frames: &[Frame]) -> Vec<Gesture> {
        frames.iter().filter_map(|f| r.feed(f)).collect()
    }

    #[test]
    fn three_finger_swipes() {
        let mut r = Recognizer::default();
        let up: Vec<_> = (0..10)
            .map(|i| fingers(3, 0.5, 0.7 - i as f32 * 0.04, 0.05))
            .collect();
        assert_eq!(run(&mut r, &up), vec![Gesture::ThreeUp], "once per touch");
        r.feed(&Frame::default());
        let left: Vec<_> = (0..10)
            .map(|i| fingers(3, 0.7 - i as f32 * 0.04, 0.5, 0.05))
            .collect();
        assert_eq!(run(&mut r, &left), vec![Gesture::ThreeLeft]);
        r.feed(&Frame::default());
        let right: Vec<_> = (0..10)
            .map(|i| fingers(3, 0.3 + i as f32 * 0.04, 0.5, 0.05))
            .collect();
        assert_eq!(run(&mut r, &right), vec![Gesture::ThreeRight]);
    }

    #[test]
    fn four_finger_pinch_and_spread() {
        let mut r = Recognizer::default();
        let pinch: Vec<_> = (0..10)
            .map(|i| fingers(4, 0.5, 0.5, 0.25 - i as f32 * 0.02))
            .collect();
        assert_eq!(run(&mut r, &pinch), vec![Gesture::FourPinch]);
        r.feed(&Frame::default());
        let spread: Vec<_> = (0..10)
            .map(|i| fingers(4, 0.5, 0.5, 0.05 + i as f32 * 0.02))
            .collect();
        assert_eq!(run(&mut r, &spread), vec![Gesture::FourSpread]);
    }

    #[test]
    fn small_motion_and_two_fingers_do_nothing() {
        let mut r = Recognizer::default();
        let jitter: Vec<_> = (0..10)
            .map(|i| fingers(3, 0.5 + (i % 2) as f32 * 0.01, 0.5, 0.05))
            .collect();
        assert!(run(&mut r, &jitter).is_empty());
        let two: Vec<_> = (0..10)
            .map(|i| fingers(2, 0.5, 0.9 - i as f32 * 0.08, 0.05))
            .collect();
        assert!(run(&mut r, &two).is_empty());
    }

    #[test]
    fn corners_and_dwell() {
        let s = Rect::new(0, 0, 1000, 800);
        assert_eq!(corner_at(2, 2, s, 4), Some(Corner::TopLeft));
        assert_eq!(corner_at(999, 799, s, 4), Some(Corner::BottomRight));
        assert_eq!(corner_at(500, 2, s, 4), None);
        let mut d = Dwell::default();
        assert_eq!(d.feed(Some(Corner::TopRight), 0, 300), None);
        assert_eq!(d.feed(Some(Corner::TopRight), 200, 300), None);
        assert_eq!(
            d.feed(Some(Corner::TopRight), 320, 300),
            Some(Corner::TopRight)
        );
        assert_eq!(
            d.feed(Some(Corner::TopRight), 900, 300),
            None,
            "once per visit"
        );
        assert_eq!(d.feed(None, 1000, 300), None);
        assert_eq!(d.feed(Some(Corner::TopRight), 1100, 300), None);
        assert_eq!(
            d.feed(Some(Corner::TopRight), 1500, 300),
            Some(Corner::TopRight)
        );
    }
}
