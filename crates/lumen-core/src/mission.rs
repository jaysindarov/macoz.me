//! Layout and ordering for the Cmd-Tab switcher, Mission Control and App Exposé
//! (`plan.md` Phase 5). Pure code: the process feeds it window lists and screen sizes.

use crate::geometry::Rect;
use crate::window::WindowId;

/// One window as the switcher and Mission Control see it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub id: WindowId,
    pub title: String,
    /// Executable path (lower-cased by the caller if it wants case-blind grouping).
    pub program: String,
    /// Index of the virtual desktop it lives on (0-based); 0 when Spaces is unavailable.
    pub desktop: usize,
    /// Size of its last capture, used to keep the aspect ratio.
    pub width: i32,
    pub height: i32,
}

impl Entry {
    pub fn aspect(&self) -> f32 {
        if self.width > 0 && self.height > 0 {
            self.width as f32 / self.height as f32
        } else {
            16.0 / 10.0
        }
    }
}

/// Windows in most-recently-used order. The shell reports activations; the list keeps each
/// window once, newest first.
#[derive(Default, Clone, Debug)]
pub struct Recent {
    order: Vec<WindowId>,
}

impl Recent {
    pub fn touch(&mut self, id: WindowId) {
        self.order.retain(|w| *w != id);
        self.order.insert(0, id);
        self.order.truncate(256);
    }

    pub fn forget(&mut self, id: WindowId) {
        self.order.retain(|w| *w != id);
    }

    /// `entries` sorted by how recently they were used; ones never seen go last, in the
    /// order given.
    pub fn sort(&self, entries: &mut [Entry]) {
        let rank = |id: WindowId| {
            self.order
                .iter()
                .position(|w| *w == id)
                .unwrap_or(usize::MAX)
        };
        entries.sort_by_key(|e| rank(e.id));
    }
}

/// The selection after one Tab (or Shift+Tab) in the switcher. The first press already moves
/// off the current window, so opening starts at index 1 (or the last for Shift).
pub fn step(selected: usize, len: usize, backwards: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if backwards {
        (selected + len - 1) % len
    } else {
        (selected + 1) % len
    }
}

/// Where the switcher starts: the previous window, or the last one when going backwards.
pub fn start_index(len: usize, backwards: bool) -> usize {
    match len {
        0 | 1 => 0,
        _ if backwards => len - 1,
        _ => 1,
    }
}

/// Keep only the windows of the program that owns `focused` (App Exposé).
pub fn only_program(entries: &[Entry], focused: WindowId) -> Vec<Entry> {
    let Some(program) = entries
        .iter()
        .find(|e| e.id == focused)
        .map(|e| e.program.clone())
    else {
        return entries.to_vec();
    };
    entries
        .iter()
        .filter(|e| e.program == program)
        .cloned()
        .collect()
}

/// Keep only windows on one desktop.
pub fn on_desktop(entries: &[Entry], desktop: usize) -> Vec<Entry> {
    entries
        .iter()
        .filter(|e| e.desktop == desktop)
        .cloned()
        .collect()
}

/// A placed thumbnail.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Tile {
    pub index: usize,
    pub rect: Rect,
}

/// Lay `aspects` (width / height of each window) out in `area`, as large as they will go, in
/// rows read left to right. Every tile keeps its aspect ratio, is centred in its cell, and the
/// last row is centred. `gap` is the space between cells in pixels.
pub fn grid(aspects: &[f32], area: Rect, gap: i32) -> Vec<Tile> {
    let n = aspects.len();
    if n == 0 || area.width() <= 0 || area.height() <= 0 {
        return Vec::new();
    }
    // Try every column count, keep the one whose tiles come out biggest.
    let mut best: Option<(f32, usize)> = None;
    for cols in 1..=n {
        let rows = n.div_ceil(cols);
        let cw = (area.width() - gap * (cols as i32 - 1)) as f32 / cols as f32;
        let ch = (area.height() - gap * (rows as i32 - 1)) as f32 / rows as f32;
        if cw <= 0.0 || ch <= 0.0 {
            continue;
        }
        // Score by the smallest tile area, so one very wide window cannot win on its own.
        let score = aspects
            .iter()
            .map(|a| {
                let w = cw.min(ch * a);
                w * (w / a)
            })
            .fold(f32::MAX, f32::min);
        if best.map_or(true, |(s, _)| score > s) {
            best = Some((score, cols));
        }
    }
    let Some((_, cols)) = best else {
        return Vec::new();
    };
    let rows = n.div_ceil(cols);
    let cw = (area.width() - gap * (cols as i32 - 1)) / cols as i32;
    let ch = (area.height() - gap * (rows as i32 - 1)) / rows as i32;
    let mut tiles = Vec::with_capacity(n);
    for (i, a) in aspects.iter().enumerate() {
        let (row, col) = (i / cols, i % cols);
        let in_row = if row == rows - 1 {
            n - row * cols
        } else {
            cols
        };
        // Centre a short last row.
        let row_w = in_row as i32 * cw + (in_row as i32 - 1) * gap;
        let x0 = area.left + (area.width() - row_w) / 2 + col as i32 * (cw + gap);
        let y0 = area.top + row as i32 * (ch + gap);
        let w = (cw as f32).min(ch as f32 * a).max(1.0) as i32;
        let h = (w as f32 / a).max(1.0) as i32;
        let left = x0 + (cw - w) / 2;
        let top = y0 + (ch - h) / 2;
        tiles.push(Tile {
            index: i,
            rect: Rect::new(left, top, left + w, top + h),
        });
    }
    tiles
}

/// The tile under a point.
pub fn hit(tiles: &[Tile], x: i32, y: i32) -> Option<usize> {
    tiles
        .iter()
        .find(|t| x >= t.rect.left && x < t.rect.right && y >= t.rect.top && y < t.rect.bottom)
        .map(|t| t.index)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(id: isize, program: &str, desktop: usize) -> Entry {
        Entry {
            id: WindowId(id),
            title: format!("w{id}"),
            program: program.into(),
            desktop,
            width: 800,
            height: 500,
        }
    }

    #[test]
    fn recent_puts_the_last_used_first() {
        let mut r = Recent::default();
        r.touch(WindowId(1));
        r.touch(WindowId(2));
        r.touch(WindowId(3));
        r.touch(WindowId(1));
        let mut v = vec![e(2, "a", 0), e(9, "b", 0), e(1, "a", 0), e(3, "c", 0)];
        r.sort(&mut v);
        let ids: Vec<_> = v.iter().map(|x| x.id.0).collect();
        assert_eq!(ids, vec![1, 3, 2, 9], "unseen windows go last");
    }

    #[test]
    fn switcher_wraps_both_ways() {
        assert_eq!(start_index(4, false), 1);
        assert_eq!(start_index(4, true), 3);
        assert_eq!(start_index(1, false), 0);
        assert_eq!(step(3, 4, false), 0);
        assert_eq!(step(0, 4, true), 3);
        assert_eq!(step(0, 0, false), 0);
    }

    #[test]
    fn expose_keeps_one_program() {
        let v = vec![e(1, "a", 0), e(2, "b", 0), e(3, "a", 1)];
        let only = only_program(&v, WindowId(1));
        assert_eq!(only.iter().map(|x| x.id.0).collect::<Vec<_>>(), vec![1, 3]);
        assert_eq!(on_desktop(&v, 1).len(), 1);
    }

    #[test]
    fn grid_tiles_stay_inside_and_keep_aspect() {
        let area = Rect::new(0, 100, 1000, 700);
        let aspects = [1.6, 1.6, 1.6, 1.6, 1.6];
        let tiles = grid(&aspects, area, 20);
        assert_eq!(tiles.len(), 5);
        for t in &tiles {
            assert!(t.rect.left >= area.left && t.rect.right <= area.right);
            assert!(t.rect.top >= area.top && t.rect.bottom <= area.bottom);
            let a = t.rect.width() as f32 / t.rect.height() as f32;
            assert!((a - 1.6).abs() < 0.05, "aspect {a}");
        }
        for (i, a) in tiles.iter().enumerate() {
            for b in &tiles[i + 1..] {
                let apart = a.rect.right <= b.rect.left
                    || b.rect.right <= a.rect.left
                    || a.rect.bottom <= b.rect.top
                    || b.rect.bottom <= a.rect.top;
                assert!(apart, "tiles overlap");
            }
        }
    }

    #[test]
    fn one_window_fills_the_area() {
        let area = Rect::new(0, 0, 1000, 600);
        let t = grid(&[1.6], area, 20);
        assert_eq!(t[0].rect.height(), 600, "limited by height");
        assert_eq!(t[0].rect.left, (1000 - t[0].rect.width()) / 2);
        assert!(grid(&[], area, 20).is_empty());
    }

    #[test]
    fn hit_finds_the_tile() {
        let tiles = grid(&[1.5, 1.5], Rect::new(0, 0, 800, 400), 10);
        let c = tiles[1].rect;
        assert_eq!(
            hit(&tiles, (c.left + c.right) / 2, (c.top + c.bottom) / 2),
            Some(1)
        );
        assert_eq!(hit(&tiles, -5, -5), None);
    }
}
