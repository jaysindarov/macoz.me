//! The desktop's icon grid for Full Shell Mode (`plan.md` Phase 9): which items to show, in what
//! order, where each goes, and what a click means. Pure; `macoz-desktop` draws it.

use crate::geometry::Rect;

/// One thing on the desktop: a file or folder from the user's or the public Desktop folder.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: String,
    /// What is shown: the file name without `.lnk`/`.url`, which Windows hides too.
    pub label: String,
    pub is_dir: bool,
}

/// The label for a file name: shortcut extensions are hidden, as Explorer does.
pub fn label_of(file_name: &str) -> String {
    let lower = file_name.to_ascii_lowercase();
    for ext in [".lnk", ".url"] {
        if lower.ends_with(ext) {
            return file_name[..file_name.len() - ext.len()].to_string();
        }
    }
    file_name.to_string()
}

/// Items the desktop skips: Windows' own housekeeping files and anything hidden by name.
pub fn is_hidden_name(file_name: &str) -> bool {
    let l = file_name.to_ascii_lowercase();
    l == "desktop.ini" || l == "thumbs.db" || l.starts_with('.') || l.starts_with("~$")
}

/// Folders first, then by name without regard to case; the same name from the public and the
/// user's Desktop shows once (the user's wins).
pub fn arrange(mut entries: Vec<Entry>) -> Vec<Entry> {
    entries.sort_by(|a, b| {
        b.is_dir.cmp(&a.is_dir).then_with(|| {
            a.label
                .to_ascii_lowercase()
                .cmp(&b.label.to_ascii_lowercase())
        })
    });
    let mut out: Vec<Entry> = Vec::new();
    for e in entries {
        if !out
            .iter()
            .any(|o| o.label.eq_ignore_ascii_case(&e.label) && o.is_dir == e.is_dir)
        {
            out.push(e);
        }
    }
    out
}

/// Cell geometry in pixels.
#[derive(Clone, Copy, Debug)]
pub struct Cells {
    pub width: i32,
    pub height: i32,
}

/// Where each of `count` items goes: columns fill top to bottom starting at the top-left of
/// `area`, then the next column to the right (Windows' own order).
pub fn positions(count: usize, area: Rect, cells: Cells) -> Vec<Rect> {
    let per_column = ((area.height() / cells.height.max(1)).max(1)) as usize;
    (0..count)
        .map(|i| {
            let (col, row) = (i / per_column, i % per_column);
            let x = area.left + col as i32 * cells.width;
            let y = area.top + row as i32 * cells.height;
            Rect::new(x, y, x + cells.width, y + cells.height)
        })
        .collect()
}

pub fn hit(rects: &[Rect], x: i32, y: i32) -> Option<usize> {
    rects
        .iter()
        .position(|r| x >= r.left && x < r.right && y >= r.top && y < r.bottom)
}

/// Tells a double-click from two single ones: the same item, within `window_ms`.
#[derive(Default)]
pub struct DoubleClick {
    last: Option<(usize, u64)>,
}

impl DoubleClick {
    /// `index` is the item clicked (`None` for empty space); returns true on the second click.
    pub fn click(&mut self, index: Option<usize>, now_ms: u64, window_ms: u64) -> bool {
        let Some(i) = index else {
            self.last = None;
            return false;
        };
        match self.last {
            Some((j, t)) if j == i && now_ms.saturating_sub(t) <= window_ms => {
                self.last = None;
                true
            }
            _ => {
                self.last = Some((i, now_ms));
                false
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn e(label: &str, dir: bool) -> Entry {
        Entry {
            path: format!(r"C:\Desktop\{label}"),
            label: label.into(),
            is_dir: dir,
        }
    }

    #[test]
    fn labels_hide_shortcut_extensions() {
        assert_eq!(label_of("Chrome.lnk"), "Chrome");
        assert_eq!(label_of("Site.URL"), "Site");
        assert_eq!(label_of("notes.txt"), "notes.txt");
        assert_eq!(label_of(".lnk"), "");
    }

    #[test]
    fn housekeeping_files_are_hidden() {
        for n in [
            "desktop.ini",
            "Desktop.INI",
            "Thumbs.db",
            ".DS_Store",
            "~$doc.docx",
        ] {
            assert!(is_hidden_name(n), "{n}");
        }
        assert!(!is_hidden_name("report.docx"));
    }

    #[test]
    fn folders_come_first_then_names_and_duplicates_collapse() {
        let v = arrange(vec![
            e("zeta.txt", false),
            e("Alpha", true),
            e("beta.txt", false),
            e("alpha", true),
            e("Docs", true),
        ]);
        let labels: Vec<_> = v.iter().map(|x| x.label.as_str()).collect();
        assert_eq!(labels, vec!["Alpha", "Docs", "beta.txt", "zeta.txt"]);
    }

    #[test]
    fn grid_fills_columns_top_to_bottom() {
        let area = Rect::new(0, 26, 400, 26 + 3 * 100 + 20);
        let cells = Cells {
            width: 90,
            height: 100,
        };
        let p = positions(7, area, cells);
        assert_eq!(p[0], Rect::new(0, 26, 90, 126));
        assert_eq!(p[2], Rect::new(0, 226, 90, 326));
        assert_eq!(
            p[3],
            Rect::new(90, 26, 180, 126),
            "fourth item starts the second column"
        );
        assert_eq!(hit(&p, 95, 30), Some(3));
        assert_eq!(hit(&p, 399, 399), None);
    }

    #[test]
    fn a_tiny_area_still_gives_one_row() {
        let p = positions(
            3,
            Rect::new(0, 0, 300, 10),
            Cells {
                width: 90,
                height: 100,
            },
        );
        assert_eq!(p[1].left, 90);
    }

    #[test]
    fn double_click_needs_the_same_item_quickly() {
        let mut d = DoubleClick::default();
        assert!(!d.click(Some(2), 1000, 400));
        assert!(d.click(Some(2), 1300, 400));
        assert!(!d.click(Some(2), 1350, 400), "the pair was used up");
        assert!(!d.click(Some(1), 2000, 400));
        assert!(!d.click(Some(2), 2100, 400), "different item");
        assert!(!d.click(Some(2), 3000, 400), "too slow");
        assert!(!d.click(None, 3100, 400));
    }
}
