//! The widget host: which widgets are on the canvas, their sizes, how they pack into two
//! columns, Edit mode, and the saved layout. Pure logic (`knowledge.md` #38).

use serde::{Deserialize, Serialize};

use crate::panels::Box2;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum WidgetKind {
    Battery,
    Calendar,
    Weather,
    AnalogClock,
    FlipClock,
    Photos,
    NowPlaying,
}

impl WidgetKind {
    pub const ALL: [WidgetKind; 7] = [
        WidgetKind::Calendar,
        WidgetKind::Battery,
        WidgetKind::Weather,
        WidgetKind::AnalogClock,
        WidgetKind::FlipClock,
        WidgetKind::Photos,
        WidgetKind::NowPlaying,
    ];

    pub fn title(self) -> &'static str {
        match self {
            WidgetKind::Battery => "Batteries",
            WidgetKind::Calendar => "Calendar",
            WidgetKind::Weather => "Weather",
            WidgetKind::AnalogClock => "Clock",
            WidgetKind::FlipClock => "Flip Clock",
            WidgetKind::Photos => "Photos",
            WidgetKind::NowPlaying => "Now Playing",
        }
    }

    /// Sizes this widget can take (a month grid does not fit in a small square).
    pub fn sizes(self) -> &'static [Size] {
        match self {
            WidgetKind::Calendar => &[Size::Small, Size::Medium, Size::Large],
            WidgetKind::Weather => &[Size::Small, Size::Medium, Size::Large],
            WidgetKind::Photos | WidgetKind::Battery => &[Size::Small, Size::Medium, Size::Large],
            WidgetKind::AnalogClock => &[Size::Small, Size::Medium],
            WidgetKind::FlipClock => &[Size::Small, Size::Medium],
            WidgetKind::NowPlaying => &[Size::Small, Size::Medium],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Size {
    Small,
    Medium,
    Large,
}

impl Size {
    pub fn letter(self) -> &'static str {
        match self {
            Size::Small => "S",
            Size::Medium => "M",
            Size::Large => "L",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct WidgetSpec {
    pub kind: WidgetKind,
    pub size: Size,
}

/// Per-widget settings that are not part of the layout.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetSettings {
    /// Weather is off until the user turns it on: it sends coordinates to a weather service.
    pub weather_enabled: bool,
    pub latitude: f64,
    pub longitude: f64,
    pub celsius: bool,
    /// Folder of pictures for the Photos widget; empty means the Pictures folder.
    pub photos_folder: String,
    pub flip_24h: bool,
    /// The place name the Weather widget shows (typed in; Macoz never looks it up). Empty shows
    /// "My Location".
    pub weather_place: String,
}

impl Default for WidgetSettings {
    fn default() -> Self {
        Self {
            weather_enabled: false,
            latitude: 0.0,
            longitude: 0.0,
            celsius: true,
            photos_folder: String::new(),
            flip_24h: true,
            weather_place: String::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct WidgetLayout {
    pub schema: u32,
    pub widgets: Vec<WidgetSpec>,
    pub settings: WidgetSettings,
}

impl Default for WidgetLayout {
    fn default() -> Self {
        Self {
            schema: 1,
            widgets: vec![
                WidgetSpec {
                    kind: WidgetKind::Calendar,
                    size: Size::Medium,
                },
                WidgetSpec {
                    kind: WidgetKind::AnalogClock,
                    size: Size::Small,
                },
                WidgetSpec {
                    kind: WidgetKind::Battery,
                    size: Size::Small,
                },
                WidgetSpec {
                    kind: WidgetKind::NowPlaying,
                    size: Size::Medium,
                },
            ],
            settings: WidgetSettings::default(),
        }
    }
}

impl WidgetLayout {
    /// Parse the saved layout. Anything unreadable gives the default; a widget of a kind this
    /// build does not know is dropped (the file may come from a newer Macoz).
    pub fn parse(text: &str) -> Self {
        serde_json::from_str::<serde_json::Value>(text)
            .ok()
            .and_then(|mut v| {
                if let Some(list) = v.get_mut("widgets").and_then(|w| w.as_array_mut()) {
                    list.retain(|w| serde_json::from_value::<WidgetSpec>(w.clone()).is_ok());
                }
                serde_json::from_value::<WidgetLayout>(v).ok()
            })
            .map(WidgetLayout::normalised)
            .unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Every widget at a size it supports, and no kind twice.
    pub fn normalised(mut self) -> Self {
        let mut seen: Vec<WidgetKind> = Vec::new();
        self.widgets.retain(|w| {
            if seen.contains(&w.kind) {
                false
            } else {
                seen.push(w.kind);
                true
            }
        });
        for w in &mut self.widgets {
            if !w.kind.sizes().contains(&w.size) {
                w.size = w.kind.sizes()[0];
            }
        }
        self
    }

    /// Kinds not on the canvas yet.
    pub fn available(&self) -> Vec<WidgetKind> {
        WidgetKind::ALL
            .into_iter()
            .filter(|k| !self.widgets.iter().any(|w| w.kind == *k))
            .collect()
    }

    pub fn add(&mut self, kind: WidgetKind) {
        if !self.widgets.iter().any(|w| w.kind == kind) {
            self.widgets.push(WidgetSpec {
                kind,
                size: kind.sizes()[0],
            });
        }
    }

    pub fn remove(&mut self, index: usize) {
        if index < self.widgets.len() {
            self.widgets.remove(index);
        }
    }

    /// Next size this widget supports, wrapping.
    pub fn cycle_size(&mut self, index: usize) {
        if let Some(w) = self.widgets.get_mut(index) {
            let sizes = w.kind.sizes();
            let at = sizes.iter().position(|s| *s == w.size).unwrap_or(0);
            w.size = sizes[(at + 1) % sizes.len()];
        }
    }

    pub fn move_to(&mut self, from: usize, to: usize) {
        if from < self.widgets.len() && to < self.widgets.len() && from != to {
            let w = self.widgets.remove(from);
            self.widgets.insert(to, w);
        }
    }
}

/// Space between widgets, as on macOS: they float apart rather than tile.
pub const COLUMN_GAP: f32 = 14.0;
pub const ROW_HEIGHT: f32 = 150.0;

/// A widget placed on the canvas: its index in the layout and its box, relative to the canvas's
/// top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placed {
    pub index: usize,
    pub bounds: Box2,
}

/// Pack widgets in order into two columns of `width` total. A small widget takes half a row and
/// pairs with the next small one; medium and large take the full width (large is two rows tall).
/// Returns the placements and the canvas height.
pub fn pack(widgets: &[WidgetSpec], width: f32) -> (Vec<Placed>, f32) {
    let col = (width - COLUMN_GAP) / 2.0;
    let mut out = Vec::new();
    let mut y = 0.0;
    let mut half_open = false; // a small widget sits in the left half of the current row
    for (index, w) in widgets.iter().enumerate() {
        match w.size {
            Size::Small => {
                let x = if half_open { col + COLUMN_GAP } else { 0.0 };
                out.push(Placed {
                    index,
                    bounds: Box2::new(x, y, col, ROW_HEIGHT),
                });
                if half_open {
                    y += ROW_HEIGHT + COLUMN_GAP;
                }
                half_open = !half_open;
            }
            Size::Medium | Size::Large => {
                if half_open {
                    y += ROW_HEIGHT + COLUMN_GAP;
                    half_open = false;
                }
                let h = if w.size == Size::Large {
                    ROW_HEIGHT * 2.0 + COLUMN_GAP
                } else {
                    ROW_HEIGHT
                };
                out.push(Placed {
                    index,
                    bounds: Box2::new(0.0, y, width, h),
                });
                y += h + COLUMN_GAP;
            }
        }
    }
    if half_open {
        y += ROW_HEIGHT + COLUMN_GAP;
    }
    (out, (y - COLUMN_GAP).max(0.0))
}

/// Where a widget dragged to (`x`, `y`) belongs: the placed widget whose centre is nearest.
pub fn drop_index(placed: &[Placed], x: f32, y: f32) -> Option<usize> {
    placed
        .iter()
        .min_by(|a, b| {
            let d = |p: &Placed| {
                (p.bounds.x + p.bounds.w / 2.0 - x).hypot(p.bounds.y + p.bounds.h / 2.0 - y)
            };
            d(a).total_cmp(&d(b))
        })
        .map(|p| p.index)
}

/// What a click on the canvas means in Edit mode.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WidgetAction {
    Remove(usize),
    CycleSize(usize),
    Add(WidgetKind),
    /// A press on the widget body: start dragging it (Edit mode) or use it (normal mode).
    Press(usize),
}

pub const BADGE: f32 = 24.0;

/// Edit-mode hit: the remove badge (top-left) and size badge (top-right) of each widget, then
/// the widget body. `add_chips` are the places of the "add" chips below the canvas.
pub fn edit_hit(
    placed: &[Placed],
    add_chips: &[(WidgetKind, Box2)],
    x: f32,
    y: f32,
) -> Option<WidgetAction> {
    for (kind, b) in add_chips {
        if b.contains(x, y) {
            return Some(WidgetAction::Add(*kind));
        }
    }
    for p in placed {
        let remove = Box2::new(p.bounds.x + 4.0, p.bounds.y + 4.0, BADGE, BADGE);
        let size = Box2::new(
            p.bounds.x + p.bounds.w - BADGE - 4.0,
            p.bounds.y + 4.0,
            BADGE,
            BADGE,
        );
        if remove.contains(x, y) {
            return Some(WidgetAction::Remove(p.index));
        }
        if size.contains(x, y) {
            return Some(WidgetAction::CycleSize(p.index));
        }
        if p.bounds.contains(x, y) {
            return Some(WidgetAction::Press(p.index));
        }
    }
    None
}

/// The "add" chips for kinds not on the canvas, laid out in rows below `top`.
pub fn add_chips(available: &[WidgetKind], top: f32, width: f32) -> (Vec<(WidgetKind, Box2)>, f32) {
    let (mut x, mut y) = (0.0, top);
    let mut out = Vec::new();
    for kind in available {
        let w = 18.0 + kind.title().len() as f32 * 7.0 + 12.0;
        if x + w > width && x > 0.0 {
            x = 0.0;
            y += 34.0;
        }
        out.push((*kind, Box2::new(x, y, w, 28.0)));
        x += w + 6.0;
    }
    (out, if available.is_empty() { top } else { y + 28.0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(kind: WidgetKind, size: Size) -> WidgetSpec {
        WidgetSpec { kind, size }
    }

    #[test]
    fn two_small_widgets_share_a_row_and_a_medium_takes_the_next() {
        let w = [
            spec(WidgetKind::AnalogClock, Size::Small),
            spec(WidgetKind::Battery, Size::Small),
            spec(WidgetKind::Calendar, Size::Medium),
        ];
        let (p, h) = pack(&w, 356.0);
        assert_eq!(p[0].bounds.y, p[1].bounds.y);
        assert!(p[1].bounds.x > p[0].bounds.x);
        assert_eq!(p[2].bounds.w, 356.0);
        assert!(p[2].bounds.y > p[0].bounds.y);
        assert_eq!(h, p[2].bounds.bottom());
    }

    #[test]
    fn a_lone_small_widget_leaves_its_row_to_itself_before_a_medium() {
        let w = [
            spec(WidgetKind::AnalogClock, Size::Small),
            spec(WidgetKind::Calendar, Size::Medium),
        ];
        let (p, _) = pack(&w, 356.0);
        assert!(p[1].bounds.y >= p[0].bounds.bottom());
    }

    #[test]
    fn large_is_two_rows_and_nothing_overlaps() {
        let w = [
            spec(WidgetKind::Weather, Size::Large),
            spec(WidgetKind::Photos, Size::Small),
            spec(WidgetKind::Battery, Size::Small),
            spec(WidgetKind::NowPlaying, Size::Medium),
        ];
        let (p, h) = pack(&w, 356.0);
        assert!(p[0].bounds.h > ROW_HEIGHT * 1.9);
        for (i, a) in p.iter().enumerate() {
            assert!(a.bounds.x + a.bounds.w <= 356.01 && a.bounds.bottom() <= h + 0.01);
            for b in &p[i + 1..] {
                let apart = a.bounds.x + a.bounds.w <= b.bounds.x + 0.01
                    || b.bounds.x + b.bounds.w <= a.bounds.x + 0.01
                    || a.bounds.bottom() <= b.bounds.y + 0.01
                    || b.bounds.bottom() <= a.bounds.y + 0.01;
                assert!(apart, "{a:?} overlaps {b:?}");
            }
        }
    }

    #[test]
    fn an_empty_canvas_has_no_height() {
        assert_eq!(pack(&[], 356.0), (vec![], 0.0));
    }

    #[test]
    fn editing_adds_removes_resizes_and_reorders() {
        let mut l = WidgetLayout::default();
        let n = l.widgets.len();
        l.add(WidgetKind::Weather);
        l.add(WidgetKind::Weather);
        assert_eq!(l.widgets.len(), n + 1, "a kind appears once");
        assert!(!l.available().contains(&WidgetKind::Weather));
        let w = l.widgets.len() - 1;
        l.cycle_size(w);
        assert_eq!(l.widgets[w].size, Size::Medium);
        l.cycle_size(w);
        l.cycle_size(w);
        assert_eq!(l.widgets[w].size, Size::Small, "wraps");
        l.move_to(w, 0);
        assert_eq!(l.widgets[0].kind, WidgetKind::Weather);
        l.remove(0);
        assert!(l.available().contains(&WidgetKind::Weather));
        l.move_to(0, 99);
        l.remove(99);
    }

    #[test]
    fn a_size_a_widget_cannot_take_is_corrected_and_duplicates_dropped() {
        let l = WidgetLayout {
            widgets: vec![
                spec(WidgetKind::AnalogClock, Size::Large),
                spec(WidgetKind::AnalogClock, Size::Small),
                // The calendar can be small, as on macOS.
                spec(WidgetKind::Calendar, Size::Small),
            ],
            ..WidgetLayout::default()
        }
        .normalised();
        assert_eq!(l.widgets.len(), 2);
        assert!(WidgetKind::AnalogClock.sizes().contains(&l.widgets[0].size));
        assert_eq!(l.widgets[1].size, Size::Small);
    }

    #[test]
    fn the_layout_round_trips_and_survives_damage() {
        let l = WidgetLayout::default();
        assert_eq!(WidgetLayout::parse(&l.to_json()), l);
        assert_eq!(WidgetLayout::parse("not json"), WidgetLayout::default());
        let future =
            r#"{"widgets":[{"kind":"hologram","size":"small"},{"kind":"photos","size":"large"}]}"#;
        let parsed = WidgetLayout::parse(future);
        assert_eq!(parsed.widgets, vec![spec(WidgetKind::Photos, Size::Large)]);
        assert!(
            !parsed.settings.weather_enabled,
            "weather stays off until asked for"
        );
    }

    #[test]
    fn edit_hits_find_badges_chips_and_bodies() {
        let w = [spec(WidgetKind::Photos, Size::Medium)];
        let (placed, h) = pack(&w, 356.0);
        let (chips, _) = add_chips(&[WidgetKind::Weather], h + 10.0, 356.0);
        let b = placed[0].bounds;
        assert_eq!(
            edit_hit(&placed, &chips, b.x + 8.0, b.y + 8.0),
            Some(WidgetAction::Remove(0))
        );
        assert_eq!(
            edit_hit(&placed, &chips, b.x + b.w - 10.0, b.y + 8.0),
            Some(WidgetAction::CycleSize(0))
        );
        assert_eq!(
            edit_hit(&placed, &chips, b.x + 100.0, b.y + 80.0),
            Some(WidgetAction::Press(0))
        );
        let c = chips[0].1;
        assert_eq!(
            edit_hit(&placed, &chips, c.x + 3.0, c.y + 3.0),
            Some(WidgetAction::Add(WidgetKind::Weather))
        );
        assert_eq!(edit_hit(&placed, &chips, 5.0, 9999.0), None);
    }

    #[test]
    fn dropping_picks_the_nearest_widget() {
        let w = [
            spec(WidgetKind::AnalogClock, Size::Small),
            spec(WidgetKind::Battery, Size::Small),
            spec(WidgetKind::Calendar, Size::Medium),
        ];
        let (p, _) = pack(&w, 356.0);
        assert_eq!(drop_index(&p, 300.0, 40.0), Some(1));
        assert_eq!(drop_index(&p, 100.0, 400.0), Some(2));
        assert_eq!(drop_index(&[], 0.0, 0.0), None);
    }
}

/// Picture files in a folder, in name order, for the Photos widget. `extensions` are lower case.
pub fn photo_candidates(names: &[String]) -> Vec<String> {
    let mut out: Vec<String> = names
        .iter()
        .filter(|n| {
            let lower = n.to_ascii_lowercase();
            [".jpg", ".jpeg", ".png"].iter().any(|e| lower.ends_with(e))
        })
        .cloned()
        .collect();
    out.sort_by_key(|n| n.to_lowercase());
    out
}

/// Which picture to show after `seconds` have passed, changing every `period` seconds.
pub fn photo_index(count: usize, seconds: u64, period: u64) -> Option<usize> {
    (count > 0).then(|| ((seconds / period.max(1)) as usize) % count)
}

#[cfg(test)]
mod photo_tests {
    use super::*;

    #[test]
    fn only_pictures_in_name_order() {
        let names = ["b.PNG", "notes.txt", "a.jpg", "c.jpeg", "d.gif"].map(String::from);
        assert_eq!(photo_candidates(&names), ["a.jpg", "b.PNG", "c.jpeg"]);
    }

    #[test]
    fn rotates_through_the_pictures() {
        assert_eq!(photo_index(3, 0, 30), Some(0));
        assert_eq!(photo_index(3, 31, 30), Some(1));
        assert_eq!(photo_index(3, 95, 30), Some(0));
        assert_eq!(photo_index(0, 5, 30), None);
    }
}
