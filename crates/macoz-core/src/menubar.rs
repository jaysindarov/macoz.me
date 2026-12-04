//! What the menu bar shows and where: the clock text, the battery item, and the right-aligned
//! row of status items. Pure logic; `macoz-menubar` draws it (`knowledge.md` #32).

/// Shape of the bar, mirroring `design/tokens.json` → `menubar`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Metrics {
    pub height: f32,
    pub item_gap: f32,
    pub padding_x: f32,
    pub font_size: f32,
    /// Battery glyph size.
    pub battery_width: f32,
    pub battery_height: f32,
}

impl Default for Metrics {
    fn default() -> Self {
        Self {
            height: 26.0,
            item_gap: 14.0,
            padding_x: 12.0,
            font_size: 13.0,
            battery_width: 24.0,
            battery_height: 11.0,
        }
    }
}

/// Local date and time, as Windows reports it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LocalTime {
    pub year: u16,
    /// 1–12.
    pub month: u8,
    pub day: u8,
    /// 0 = Sunday.
    pub weekday: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub millisecond: u16,
}

const WEEKDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// The clock as the reference shows it: `Mon 30 Nov  22:15` (24-hour) or
/// `Mon 30 Nov  10:15 PM`. English names for now; localisation comes with the settings window.
pub fn clock_text(t: &LocalTime, use_24h: bool) -> String {
    let day = WEEKDAYS[(t.weekday % 7) as usize];
    let month = MONTHS[(t.month.clamp(1, 12) - 1) as usize];
    if use_24h {
        format!("{day} {} {month}  {:02}:{:02}", t.day, t.hour, t.minute)
    } else {
        let hour = match t.hour % 12 {
            0 => 12,
            h => h,
        };
        let suffix = if t.hour < 12 { "AM" } else { "PM" };
        format!("{day} {} {month}  {hour}:{:02} {suffix}", t.day, t.minute)
    }
}

/// Milliseconds until the clock text changes (the next minute), never less than a few
/// milliseconds so a timer set a hair early does not fire twice for one minute.
pub fn ms_until_next_minute(t: &LocalTime) -> u32 {
    let into_minute = t.second as u32 * 1000 + t.millisecond as u32;
    (60_000 - into_minute.min(59_999)).max(20)
}

/// Battery facts from Windows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Battery {
    /// 0–100, if Windows knows it.
    pub percent: Option<u8>,
    pub charging: bool,
}

/// The battery to show, from the raw `SYSTEM_POWER_STATUS` fields. `None` on a desktop PC
/// (no battery), where the item is simply left out.
pub fn battery_from_status(flag: u8, percent: u8, ac_online: bool) -> Option<Battery> {
    const NO_BATTERY: u8 = 128;
    const CHARGING: u8 = 8;
    if flag == NO_BATTERY {
        return None;
    }
    let percent = (percent <= 100).then_some(percent);
    Some(Battery {
        percent,
        charging: flag != 255
            && (flag & CHARGING != 0 || (ac_online && percent.is_some_and(|p| p < 100))),
    })
}

/// `78%`, or nothing when the level is unknown.
pub fn battery_text(b: &Battery) -> Option<String> {
    b.percent.map(|p| format!("{p}%"))
}

/// Left edges of items laid out right to left: the last item ends `padding_x` from the right
/// edge, each earlier one `item_gap` to its left. Returned in the order of `widths`.
pub fn right_aligned_x(widths: &[f32], bar_width: f32, m: &Metrics) -> Vec<f32> {
    let mut x = bar_width - m.padding_x;
    let mut out = vec![0.0; widths.len()];
    for (i, w) in widths.iter().enumerate().rev() {
        x -= w;
        out[i] = x;
        x -= m.item_gap;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn t(hour: u8, minute: u8, second: u8, ms: u16) -> LocalTime {
        // Monday 30 November 2026
        LocalTime {
            year: 2026,
            month: 11,
            day: 30,
            weekday: 1,
            hour,
            minute,
            second,
            millisecond: ms,
        }
    }

    #[test]
    fn clock_matches_the_reference() {
        assert_eq!(clock_text(&t(22, 15, 0, 0), true), "Mon 30 Nov  22:15");
        assert_eq!(clock_text(&t(9, 5, 0, 0), true), "Mon 30 Nov  09:05");
    }

    #[test]
    fn twelve_hour_clock_handles_midnight_and_noon() {
        assert_eq!(clock_text(&t(22, 15, 0, 0), false), "Mon 30 Nov  10:15 PM");
        assert_eq!(clock_text(&t(0, 7, 0, 0), false), "Mon 30 Nov  12:07 AM");
        assert_eq!(clock_text(&t(12, 0, 0, 0), false), "Mon 30 Nov  12:00 PM");
    }

    #[test]
    fn the_clock_timer_fires_at_the_next_minute() {
        assert_eq!(ms_until_next_minute(&t(1, 1, 0, 0)), 60_000);
        assert_eq!(ms_until_next_minute(&t(1, 1, 30, 250)), 29_750);
        assert!(ms_until_next_minute(&t(1, 1, 59, 999)) >= 20);
    }

    #[test]
    fn battery_from_windows_flags() {
        assert_eq!(battery_from_status(128, 255, true), None); // desktop
        let b = battery_from_status(1, 78, false).unwrap();
        assert_eq!((b.percent, b.charging), (Some(78), false));
        let b = battery_from_status(9, 40, true).unwrap(); // high + charging
        assert!(b.charging);
        let full = battery_from_status(1, 100, true).unwrap();
        assert!(!full.charging, "plugged in and full is not charging");
        let unknown = battery_from_status(255, 255, true).unwrap();
        assert_eq!((unknown.percent, unknown.charging), (None, false));
        assert_eq!(battery_text(&unknown), None);
        assert_eq!(battery_text(&b).as_deref(), Some("40%"));
    }

    #[test]
    fn items_pack_against_the_right_edge() {
        let m = Metrics::default();
        let xs = right_aligned_x(&[40.0, 120.0], 1000.0, &m);
        assert_eq!(xs[1] + 120.0, 1000.0 - m.padding_x);
        assert_eq!(xs[0] + 40.0 + m.item_gap, xs[1]);
        assert!(right_aligned_x(&[], 100.0, &m).is_empty());
    }
}

// ---------------------------------------------------------------------------------------
// Calendar popover
// ---------------------------------------------------------------------------------------

/// Days in `month` (1–12) of `year`.
pub fn days_in_month(year: u16, month: u8) -> u8 {
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
        4 | 6 | 9 | 11 => 30,
        _ => {
            let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
            if leap {
                29
            } else {
                28
            }
        }
    }
}

/// Day of the week of a date, 0 = Sunday (Sakamoto's method).
pub fn weekday_of(year: u16, month: u8, day: u8) -> u8 {
    const T: [i32; 12] = [0, 3, 2, 5, 0, 3, 5, 1, 4, 6, 2, 4];
    let mut y = i32::from(year);
    let m = i32::from(month.clamp(1, 12));
    if m < 3 {
        y -= 1;
    }
    ((y + y / 4 - y / 100 + y / 400 + T[(m - 1) as usize] + i32::from(day)) % 7) as u8
}

/// `delta` months from (`year`, `month`), clamped to the years Windows can show.
pub fn shift_month(year: u16, month: u8, delta: i32) -> (u16, u8) {
    let index = i32::from(year) * 12 + i32::from(month) - 1 + delta;
    let index = index.clamp(1601 * 12, 9998 * 12 + 11);
    ((index / 12) as u16, (index % 12) as u8 + 1)
}

/// A month as six weeks of seven days (`None` outside the month). `first_weekday` is the
/// column the week starts on: 0 = Sunday, 1 = Monday. Always six rows, so the popover does
/// not change height from month to month.
pub fn month_grid(year: u16, month: u8, first_weekday: u8) -> [[Option<u8>; 7]; 6] {
    let mut grid = [[None; 7]; 6];
    let lead = (weekday_of(year, month, 1) + 7 - first_weekday % 7) % 7;
    for day in 1..=days_in_month(year, month) {
        let slot = lead as usize + usize::from(day) - 1;
        grid[slot / 7][slot % 7] = Some(day);
    }
    grid
}

/// `December 2026`.
pub fn month_title(year: u16, month: u8) -> String {
    const FULL: [&str; 12] = [
        "January",
        "February",
        "March",
        "April",
        "May",
        "June",
        "July",
        "August",
        "September",
        "October",
        "November",
        "December",
    ];
    format!("{} {year}", FULL[(month.clamp(1, 12) - 1) as usize])
}

/// Column headings for a week starting on `first_weekday`.
pub fn weekday_headings(first_weekday: u8) -> [&'static str; 7] {
    const H: [&str; 7] = ["S", "M", "T", "W", "T", "F", "S"];
    std::array::from_fn(|i| H[(first_weekday as usize + i) % 7])
}

/// Popover geometry in logical pixels, relative to the popover's top-left.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CalendarMetrics {
    pub width: f32,
    pub padding: f32,
    pub header_height: f32,
    pub weekday_height: f32,
    pub cell: f32,
    pub radius: f32,
}

impl Default for CalendarMetrics {
    fn default() -> Self {
        Self {
            width: 252.0,
            padding: 12.0,
            header_height: 34.0,
            weekday_height: 22.0,
            cell: 32.0,
            radius: 12.0,
        }
    }
}

impl CalendarMetrics {
    pub fn height(&self) -> f32 {
        self.padding * 2.0 + self.header_height + self.weekday_height + 6.0 * self.cell
    }

    /// Top-left of the day cell at (`row`, `col`).
    pub fn cell_origin(&self, row: usize, col: usize) -> (f32, f32) {
        (
            self.padding + col as f32 * self.cell,
            self.padding + self.header_height + self.weekday_height + row as f32 * self.cell,
        )
    }
}

/// What a click in the popover hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CalendarHit {
    PreviousMonth,
    NextMonth,
    /// The month title: back to the current month.
    Title,
    Day(u8),
    /// Inside the popover, on nothing in particular.
    Background,
}

/// Where a point (relative to the popover) lands. `None` outside the popover.
pub fn calendar_hit(
    x: f32,
    y: f32,
    year: u16,
    month: u8,
    first_weekday: u8,
    m: &CalendarMetrics,
) -> Option<CalendarHit> {
    if x < 0.0 || y < 0.0 || x >= m.width || y >= m.height() {
        return None;
    }
    let header_bottom = m.padding + m.header_height;
    if y < header_bottom {
        let arrow = m.header_height;
        return Some(if x < m.padding + arrow {
            CalendarHit::PreviousMonth
        } else if x >= m.width - m.padding - arrow {
            CalendarHit::NextMonth
        } else {
            CalendarHit::Title
        });
    }
    let grid_top = header_bottom + m.weekday_height;
    if y >= grid_top && x >= m.padding && x < m.padding + 7.0 * m.cell {
        let row = ((y - grid_top) / m.cell) as usize;
        let col = ((x - m.padding) / m.cell) as usize;
        if let Some(Some(day)) = month_grid(year, month, first_weekday)
            .get(row)
            .map(|r| r[col.min(6)])
        {
            return Some(CalendarHit::Day(day));
        }
    }
    Some(CalendarHit::Background)
}

#[cfg(test)]
mod calendar_tests {
    use super::*;

    #[test]
    fn known_dates() {
        assert_eq!(weekday_of(2026, 12, 1), 2); // Tuesday
        assert_eq!(weekday_of(2026, 12, 2), 3); // Wednesday, as the VM says
        assert_eq!(weekday_of(2000, 1, 1), 6); // Saturday
        assert_eq!(weekday_of(2024, 2, 29), 4); // Thursday
    }

    #[test]
    fn month_lengths_and_leap_years() {
        assert_eq!(days_in_month(2026, 2), 28);
        assert_eq!(days_in_month(2024, 2), 29);
        assert_eq!(days_in_month(1900, 2), 28);
        assert_eq!(days_in_month(2000, 2), 29);
        assert_eq!(days_in_month(2026, 11), 30);
        assert_eq!(days_in_month(2026, 12), 31);
    }

    #[test]
    fn december_2026_grid_starts_on_tuesday() {
        // Monday-first: Dec 1 sits in the second column.
        let g = month_grid(2026, 12, 1);
        assert_eq!(
            g[0],
            [None, Some(1), Some(2), Some(3), Some(4), Some(5), Some(6)]
        );
        assert_eq!(g[4][3], Some(31)); // Thursday
                                       // Sunday-first: Dec 1 in the third column.
        let g = month_grid(2026, 12, 0);
        assert_eq!(g[0][2], Some(1));
        let total: usize = g.iter().flatten().filter(|d| d.is_some()).count();
        assert_eq!(total, 31);
    }

    #[test]
    fn every_month_fits_in_six_rows() {
        for year in [2023u16, 2024, 2026] {
            for month in 1..=12u8 {
                for first in [0u8, 1] {
                    let g = month_grid(year, month, first);
                    let n: usize = g.iter().flatten().filter(|d| d.is_some()).count();
                    assert_eq!(n, usize::from(days_in_month(year, month)), "{year}-{month}");
                }
            }
        }
    }

    #[test]
    fn shifting_months_wraps_years() {
        assert_eq!(shift_month(2026, 12, 1), (2027, 1));
        assert_eq!(shift_month(2026, 1, -1), (2025, 12));
        assert_eq!(shift_month(2026, 6, 0), (2026, 6));
        assert_eq!(shift_month(2026, 3, 25), (2028, 4));
    }

    #[test]
    fn titles_and_headings() {
        assert_eq!(month_title(2026, 12), "December 2026");
        assert_eq!(weekday_headings(1), ["M", "T", "W", "T", "F", "S", "S"]);
        assert_eq!(weekday_headings(0)[0], "S");
    }

    #[test]
    fn clicks_land_on_the_right_things() {
        let m = CalendarMetrics::default();
        let hit = |x, y| calendar_hit(x, y, 2026, 12, 1, &m);
        assert_eq!(hit(-1.0, 10.0), None);
        assert_eq!(hit(20.0, 20.0), Some(CalendarHit::PreviousMonth));
        assert_eq!(hit(m.width - 20.0, 20.0), Some(CalendarHit::NextMonth));
        assert_eq!(hit(m.width / 2.0, 20.0), Some(CalendarHit::Title));
        // The cell holding Dec 2 (Monday-first: row 0, column 2).
        let (cx, cy) = m.cell_origin(0, 2);
        assert_eq!(hit(cx + 5.0, cy + 5.0), Some(CalendarHit::Day(2)));
        // The empty cell before Dec 1.
        let (ex, ey) = m.cell_origin(0, 0);
        assert_eq!(hit(ex + 5.0, ey + 5.0), Some(CalendarHit::Background));
        assert_eq!(hit(5.0, m.height() + 1.0), None);
    }
}

// ---------------------------------------------------------------------------------------
// Status items
// ---------------------------------------------------------------------------------------

/// How the PC is connected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Network {
    Offline,
    /// Wired (or anything that is not Wi-Fi).
    Wired,
    /// Wi-Fi with 0–5 bars, as Windows reports them.
    Wifi {
        bars: u8,
    },
}

/// Everything the status items need, gathered by `macoz-winapi`.
#[derive(Clone, Debug, PartialEq, Eq, Default)]
pub struct Status {
    pub battery: Option<Battery>,
    pub network: Option<Network>,
    /// `Some(on)` when the PC has a Bluetooth radio.
    pub bluetooth: Option<bool>,
    /// `(level 0–100, muted)` when there is an audio output.
    pub volume: Option<(u8, bool)>,
    /// Two-letter code of the keyboard layout in use, when more than one is installed.
    pub input_language: Option<String>,
    pub do_not_disturb: bool,
    /// Sensors in use right now, with the apps using each (see `sensors_in_use`).
    pub privacy: Vec<(Sensor, Vec<String>)>,
    /// Keys of the mirrored tray icons (`tray_items::TrayIcon::key`), in display order.
    pub tray: Vec<String>,
}

/// One item of the bar's right side.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Item {
    /// Another app's notification-area icon, by its registry key.
    Tray(String),
    /// A dot while an app uses the microphone, camera or location.
    Privacy(Sensor),
    Bluetooth {
        on: bool,
    },
    Volume {
        level: u8,
        muted: bool,
    },
    Input(String),
    DoNotDisturb,
    Network(Network),
    Battery(Battery),
    Spotlight,
    ControlCenter,
    Clock,
}

/// Which item was hit; the same set without the data, for click handling.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ItemKind {
    Tray,
    Privacy,
    Bluetooth,
    Volume,
    Input,
    DoNotDisturb,
    Network,
    Battery,
    Spotlight,
    ControlCenter,
    Clock,
    AppName,
}

impl Item {
    pub fn kind(&self) -> ItemKind {
        match self {
            Item::Tray(_) => ItemKind::Tray,
            Item::Privacy(_) => ItemKind::Privacy,
            Item::Bluetooth { .. } => ItemKind::Bluetooth,
            Item::Volume { .. } => ItemKind::Volume,
            Item::Input(_) => ItemKind::Input,
            Item::DoNotDisturb => ItemKind::DoNotDisturb,
            Item::Network(_) => ItemKind::Network,
            Item::Battery(_) => ItemKind::Battery,
            Item::Spotlight => ItemKind::Spotlight,
            Item::ControlCenter => ItemKind::ControlCenter,
            Item::Clock => ItemKind::Clock,
        }
    }
}

/// The items to show, left to right, in the reference's order: Bluetooth, volume, input
/// language, Do Not Disturb, Wi-Fi, battery, Spotlight, Control Center, clock. Items the PC
/// cannot have (no battery, no Bluetooth radio, one keyboard layout) are left out, and Do Not
/// Disturb shows only while it is on.
pub fn visible_items(s: &Status) -> Vec<Item> {
    let mut items: Vec<Item> = s.tray.iter().map(|k| Item::Tray(k.clone())).collect();
    items.extend(s.privacy.iter().map(|(sensor, _)| Item::Privacy(*sensor)));
    if let Some(on) = s.bluetooth {
        items.push(Item::Bluetooth { on });
    }
    if let Some((level, muted)) = s.volume {
        items.push(Item::Volume { level, muted });
    }
    if let Some(code) = &s.input_language {
        items.push(Item::Input(code.clone()));
    }
    if s.do_not_disturb {
        items.push(Item::DoNotDisturb);
    }
    if let Some(n) = s.network {
        items.push(Item::Network(n));
    }
    if let Some(b) = s.battery {
        items.push(Item::Battery(b));
    }
    items.push(Item::Spotlight);
    items.push(Item::ControlCenter);
    items.push(Item::Clock);
    items
}

/// Number of Wi-Fi arcs to draw lit (0–3) for Windows' 0–5 bars.
pub fn wifi_arcs(bars: u8) -> u8 {
    match bars {
        0 => 0,
        1 | 2 => 1,
        3 | 4 => 2,
        _ => 3,
    }
}

/// Speaker waves to draw (0–3) for a 0–100 level; none when muted.
pub fn volume_waves(level: u8, muted: bool) -> u8 {
    if muted || level == 0 {
        0
    } else if level < 34 {
        1
    } else if level < 67 {
        2
    } else {
        3
    }
}

/// The `ms-settings:` page a click on an item opens, until the Control Center and popovers
/// of Phase 3 replace them. `None` for items with no action yet.
pub fn settings_uri(kind: ItemKind) -> Option<&'static str> {
    match kind {
        ItemKind::Network => Some("ms-settings:network"),
        ItemKind::Bluetooth => Some("ms-settings:bluetooth"),
        ItemKind::Volume => Some("ms-settings:sound"),
        ItemKind::Battery => Some("ms-settings:batterysaver"),
        ItemKind::Input => Some("ms-settings:typing"),
        ItemKind::DoNotDisturb => Some("ms-settings:notifications"),
        ItemKind::Tray
        | ItemKind::Privacy
        | ItemKind::Spotlight
        | ItemKind::ControlCenter
        | ItemKind::Clock
        | ItemKind::AppName => None,
    }
}

#[cfg(test)]
mod status_tests {
    use super::*;

    #[test]
    fn a_desktop_pc_shows_only_what_it_has() {
        let items = visible_items(&Status {
            network: Some(Network::Wired),
            volume: Some((40, false)),
            ..Status::default()
        });
        let kinds: Vec<_> = items.iter().map(Item::kind).collect();
        assert_eq!(
            kinds,
            [
                ItemKind::Volume,
                ItemKind::Network,
                ItemKind::Spotlight,
                ItemKind::ControlCenter,
                ItemKind::Clock
            ]
        );
    }

    #[test]
    fn a_laptop_shows_everything_in_the_reference_order() {
        let items = visible_items(&Status {
            battery: Some(Battery {
                percent: Some(78),
                charging: true,
            }),
            network: Some(Network::Wifi { bars: 4 }),
            bluetooth: Some(true),
            volume: Some((50, false)),
            input_language: Some("EN".into()),
            do_not_disturb: true,
            privacy: Vec::new(),
            tray: Vec::new(),
        });
        let kinds: Vec<_> = items.iter().map(Item::kind).collect();
        assert_eq!(
            kinds,
            [
                ItemKind::Bluetooth,
                ItemKind::Volume,
                ItemKind::Input,
                ItemKind::DoNotDisturb,
                ItemKind::Network,
                ItemKind::Battery,
                ItemKind::Spotlight,
                ItemKind::ControlCenter,
                ItemKind::Clock
            ]
        );
    }

    #[test]
    fn privacy_dots_come_first_and_only_while_in_use() {
        let s = Status {
            privacy: vec![
                (Sensor::Microphone, vec!["Zoom".into()]),
                (Sensor::Camera, vec!["Zoom".into()]),
            ],
            network: Some(Network::Wired),
            ..Status::default()
        };
        let kinds: Vec<_> = visible_items(&s).iter().map(Item::kind).collect();
        assert_eq!(
            &kinds[..3],
            [ItemKind::Privacy, ItemKind::Privacy, ItemKind::Network]
        );
        assert!(!visible_items(&Status::default())
            .iter()
            .any(|i| i.kind() == ItemKind::Privacy));
        let faked = Status::default().with_fakes("mic:Zoom|Teams,camera:Teams");
        assert_eq!(faked.privacy.len(), 2);
        assert_eq!(faked.privacy[0].1, ["Zoom", "Teams"]);
    }

    #[test]
    fn mirrored_tray_icons_lead_the_row() {
        let s = Status {
            tray: vec!["a".into(), "b".into()],
            network: Some(Network::Wired),
            ..Status::default()
        };
        let kinds: Vec<_> = visible_items(&s).iter().map(Item::kind).collect();
        assert_eq!(
            &kinds[..3],
            [ItemKind::Tray, ItemKind::Tray, ItemKind::Network]
        );
        assert_eq!(settings_uri(ItemKind::Tray), None);
    }

    #[test]
    fn the_bar_is_never_empty() {
        let kinds: Vec<_> = visible_items(&Status::default())
            .iter()
            .map(Item::kind)
            .collect();
        assert_eq!(
            kinds,
            [
                ItemKind::Spotlight,
                ItemKind::ControlCenter,
                ItemKind::Clock
            ]
        );
    }

    #[test]
    fn signal_and_volume_glyph_levels() {
        assert_eq!([0, 1, 2, 3, 4, 5].map(wifi_arcs), [0, 1, 1, 2, 2, 3]);
        assert_eq!(volume_waves(0, false), 0);
        assert_eq!(volume_waves(80, true), 0);
        assert_eq!([10, 50, 90].map(|l| volume_waves(l, false)), [1, 2, 3]);
    }

    #[test]
    fn clicks_open_the_matching_settings_page() {
        assert_eq!(settings_uri(ItemKind::Network), Some("ms-settings:network"));
        assert_eq!(settings_uri(ItemKind::Clock), None);
        assert_eq!(settings_uri(ItemKind::Spotlight), None);
    }
}

/// Left edge of a popover whose right edge lines up with the item it opened from, kept
/// `margin` inside the bar's edges.
pub fn popover_left(anchor_right: f32, width: f32, bar_width: f32, margin: f32) -> f32 {
    (anchor_right - width)
        .min(bar_width - width - margin)
        .max(margin)
}

impl Status {
    /// Overlay test values onto real readings, for screenshots on a machine without the
    /// hardware: `wifi:4,bluetooth:on,volume:50,input:EN,dnd`. Unknown words are ignored.
    pub fn with_fakes(mut self, spec: &str) -> Self {
        for part in spec.split(',').map(str::trim).filter(|p| !p.is_empty()) {
            let (key, value) = part.split_once(':').unwrap_or((part, ""));
            match key {
                "wifi" => {
                    self.network = Some(match value.parse::<u8>() {
                        Ok(bars) => Network::Wifi { bars: bars.min(5) },
                        Err(_) => Network::Offline,
                    })
                }
                "wired" => self.network = Some(Network::Wired),
                "offline" => self.network = Some(Network::Offline),
                "bluetooth" => self.bluetooth = Some(value != "off"),
                "volume" => {
                    self.volume = Some(match value {
                        "muted" => (50, true),
                        v => (v.parse::<u8>().unwrap_or(50).min(100), false),
                    })
                }
                "input" if !value.is_empty() => self.input_language = Some(value.to_uppercase()),
                "dnd" => self.do_not_disturb = true,
                // `mic:Zoom|Teams`, `camera:Teams`, `location:Maps`: apps using the sensor.
                "mic" | "camera" | "location" if !value.is_empty() => {
                    let sensor = match key {
                        "mic" => Sensor::Microphone,
                        "camera" => Sensor::Camera,
                        _ => Sensor::Location,
                    };
                    let apps = value.split('|').map(str::to_string).collect();
                    self.privacy.retain(|(s, _)| *s != sensor);
                    self.privacy.push((sensor, apps));
                    self.privacy.sort_by_key(|(s, _)| *s);
                }
                _ => {}
            }
        }
        self
    }
}

#[cfg(test)]
mod fake_tests {
    use super::*;

    #[test]
    fn fakes_fill_in_the_missing_hardware() {
        let s = Status::default()
            .with_fakes("wifi:4, bluetooth:on, volume:50, input:en, dnd, nonsense");
        assert_eq!(s.network, Some(Network::Wifi { bars: 4 }));
        assert_eq!(s.bluetooth, Some(true));
        assert_eq!(s.volume, Some((50, false)));
        assert_eq!(s.input_language.as_deref(), Some("EN"));
        assert!(s.do_not_disturb);
        let s = Status::default().with_fakes("bluetooth:off,volume:muted,offline");
        assert_eq!(
            (s.bluetooth, s.volume, s.network),
            (Some(false), Some((50, true)), Some(Network::Offline))
        );
        assert_eq!(Status::default().with_fakes(""), Status::default());
    }

    #[test]
    fn popover_hangs_from_the_item_and_stays_on_the_bar() {
        assert_eq!(popover_left(1000.0, 250.0, 1024.0, 8.0), 750.0);
        assert_eq!(popover_left(1100.0, 250.0, 1024.0, 8.0), 766.0); // pushed back inside
        assert_eq!(popover_left(100.0, 250.0, 1024.0, 8.0), 8.0); // pushed right
    }
}

// ---------------------------------------------------------------------------------------
// Privacy indicators
// ---------------------------------------------------------------------------------------

/// What an app can be using without the user seeing it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Sensor {
    Microphone,
    Camera,
    Location,
}

impl Sensor {
    pub const ALL: [Sensor; 3] = [Sensor::Microphone, Sensor::Camera, Sensor::Location];

    /// The `ConsentStore` key Windows records it under.
    pub fn consent_key(self) -> &'static str {
        match self {
            Sensor::Microphone => "microphone",
            Sensor::Camera => "webcam",
            Sensor::Location => "location",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Sensor::Microphone => "Microphone",
            Sensor::Camera => "Camera",
            Sensor::Location => "Location",
        }
    }
}

/// One app's record under a sensor's `ConsentStore` key: Windows' own bookkeeping of when it
/// last started and stopped using the sensor (FILETIME ticks; 0 = never).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConsentEntry {
    /// The subkey name: a package family name (`Microsoft.WindowsCamera_8wekyb3d8bbwe`), or
    /// for classic apps an executable path with `\` written as `#` (`C:#Tools#rec.exe`).
    pub key: String,
    pub last_start: u64,
    pub last_stop: u64,
}

impl ConsentEntry {
    /// Windows sets `LastUsedTimeStart` when use begins and `LastUsedTimeStop` when it ends, so
    /// the sensor is in use from a start until a stop that comes after it.
    pub fn in_use(&self) -> bool {
        self.last_start != 0 && self.last_start > self.last_stop
    }
}

/// The app a consent key names, for people: a package's name without its publisher hash, or a
/// classic app's file name without `.exe`.
pub fn consent_display_name(key: &str) -> String {
    if key.contains('#') || key.contains('\\') {
        let file = key.rsplit(['#', '\\']).next().unwrap_or(key);
        return file
            .strip_suffix(".exe")
            .or_else(|| file.strip_suffix(".EXE"))
            .unwrap_or(file)
            .to_string();
    }
    let name = key.split('_').next().unwrap_or(key);
    // `Microsoft.WindowsCamera` → `WindowsCamera`: the publisher prefix says nothing to a user.
    name.rsplit('.')
        .next()
        .filter(|n| !n.is_empty())
        .unwrap_or(name)
        .to_string()
}

/// Sensors in use, each with the names of the apps using it (sorted, no duplicates).
pub fn sensors_in_use(readings: &[(Sensor, Vec<ConsentEntry>)]) -> Vec<(Sensor, Vec<String>)> {
    let mut out: Vec<(Sensor, Vec<String>)> = Vec::new();
    for (sensor, entries) in readings {
        let mut apps: Vec<String> = entries
            .iter()
            .filter(|e| e.in_use())
            .map(|e| consent_display_name(&e.key))
            .collect();
        apps.sort();
        apps.dedup();
        if !apps.is_empty() {
            out.push((*sensor, apps));
        }
    }
    out.sort_by_key(|(s, _)| *s);
    out
}

/// The dot colour for a sensor, as RGB: the macOS convention (orange for the microphone, green
/// for the camera) and blue for location.
pub fn sensor_color(sensor: Sensor) -> (u8, u8, u8) {
    match sensor {
        Sensor::Microphone => (255, 159, 10),
        Sensor::Camera => (48, 209, 88),
        Sensor::Location => (10, 132, 255),
    }
}

/// Tooltip text: `Microphone: Teams, Zoom`.
pub fn privacy_summary(in_use: &[(Sensor, Vec<String>)]) -> String {
    in_use
        .iter()
        .map(|(s, apps)| format!("{}: {}", s.label(), apps.join(", ")))
        .collect::<Vec<_>>()
        .join("\n")
}

#[cfg(test)]
mod privacy_tests {
    use super::*;

    fn entry(key: &str, start: u64, stop: u64) -> ConsentEntry {
        ConsentEntry {
            key: key.into(),
            last_start: start,
            last_stop: stop,
        }
    }

    #[test]
    fn in_use_means_started_and_not_yet_stopped() {
        assert!(entry("a", 100, 0).in_use());
        assert!(entry("a", 200, 100).in_use());
        assert!(!entry("a", 100, 200).in_use());
        assert!(!entry("a", 100, 100).in_use());
        assert!(!entry("a", 0, 0).in_use(), "never used");
    }

    #[test]
    fn names_for_people() {
        assert_eq!(
            consent_display_name("Microsoft.WindowsCamera_8wekyb3d8bbwe"),
            "WindowsCamera"
        );
        assert_eq!(consent_display_name("MSTeams_8wekyb3d8bbwe"), "MSTeams");
        assert_eq!(
            consent_display_name("C:#Program Files#Zoom#bin#Zoom.exe"),
            "Zoom"
        );
        assert_eq!(consent_display_name(r"C:\Tools\rec.exe"), "rec");
        assert_eq!(consent_display_name("weird"), "weird");
    }

    #[test]
    fn only_sensors_in_use_appear_with_sorted_unique_apps() {
        let readings = vec![
            (Sensor::Location, vec![entry("Maps_x", 5, 9)]),
            (
                Sensor::Microphone,
                vec![
                    entry("Zoom_x", 10, 0),
                    entry("C:#a#Teams.exe", 10, 0),
                    entry("Zoom_x", 10, 0),
                ],
            ),
            (Sensor::Camera, vec![]),
        ];
        let in_use = sensors_in_use(&readings);
        assert_eq!(
            in_use,
            [(
                Sensor::Microphone,
                vec!["Teams".to_string(), "Zoom".to_string()]
            )]
        );
        assert_eq!(privacy_summary(&in_use), "Microphone: Teams, Zoom");
        assert!(sensors_in_use(&[]).is_empty());
    }

    #[test]
    fn keys_and_colours_are_distinct() {
        let keys: Vec<_> = Sensor::ALL.iter().map(|s| s.consent_key()).collect();
        assert_eq!(keys, ["microphone", "webcam", "location"]);
        assert_ne!(
            sensor_color(Sensor::Microphone),
            sensor_color(Sensor::Camera)
        );
    }
}

// ---------------------------------------------------------------------------------------
// Menus: the Macoz menu and the app menu
// ---------------------------------------------------------------------------------------

/// What the Macoz menu (the mark at the left end of the bar) can do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MacozCommand {
    About,
    /// Macoz's own settings window.
    OpenSettings,
    /// Open `config.toml` in the user's editor, until Macoz has a settings window.
    OpenSettingsFile,
    OpenLogFolder,
    LockScreen,
    Sleep,
    Restart,
    ShutDown,
    LogOut,
    /// Stop Macoz and give the Windows taskbar back.
    QuitMacoz,
}

/// What the app menu (the name of the app in front) can do to that app.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AppCommand {
    /// Minimise all its windows.
    Hide,
    /// Ask all its windows to close, as their close buttons would.
    Quit,
}

/// One line of either menu.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MenuItemSpec<C> {
    Command {
        command: C,
        text: String,
        enabled: bool,
    },
    Separator,
}

/// The Macoz menu, top to bottom. Commands that end the user's session or power the PC down
/// are written with an ellipsis: they ask first (`macoz_confirmation`).
pub fn macoz_menu() -> Vec<MenuItemSpec<MacozCommand>> {
    use MenuItemSpec::{Command, Separator};
    let item = |command, text: &str| Command {
        command,
        text: text.to_string(),
        enabled: true,
    };
    vec![
        item(MacozCommand::About, "About Macoz"),
        Separator,
        item(MacozCommand::OpenSettings, "Macoz Settings\u{2026}"),
        item(MacozCommand::OpenSettingsFile, "Open Settings File"),
        item(MacozCommand::OpenLogFolder, "Show Log Folder"),
        Separator,
        item(MacozCommand::LockScreen, "Lock Screen"),
        item(MacozCommand::Sleep, "Sleep"),
        item(MacozCommand::Restart, "Restart\u{2026}"),
        item(MacozCommand::ShutDown, "Shut Down\u{2026}"),
        item(MacozCommand::LogOut, "Log Out\u{2026}"),
        Separator,
        item(MacozCommand::QuitMacoz, "Quit Macoz"),
    ]
}

/// The question to ask before `command`, or `None` if it just happens. Anything that closes
/// the user's programs gets one; locking and sleeping do not (nothing is lost).
pub fn macoz_confirmation(command: MacozCommand) -> Option<(&'static str, &'static str)> {
    match command {
        MacozCommand::Restart => Some(("Restart", "Restart this PC now? Programs will be closed.")),
        MacozCommand::ShutDown => Some((
            "Shut Down",
            "Shut down this PC now? Programs will be closed.",
        )),
        MacozCommand::LogOut => Some(("Log Out", "Log out now? Programs will be closed.")),
        MacozCommand::QuitMacoz => Some((
            "Quit Macoz",
            "Quit Macoz? The Windows taskbar will come back and the dock and menu bar will close.",
        )),
        _ => None,
    }
}

/// The app menu for the app named `app`, or `None` when nothing is in front (the desktop):
/// there is nothing to hide or quit then.
pub fn app_menu(app: Option<&str>) -> Option<Vec<MenuItemSpec<AppCommand>>> {
    let name = app.filter(|n| !n.is_empty() && *n != "Desktop")?;
    Some(vec![
        MenuItemSpec::Command {
            command: AppCommand::Hide,
            text: format!("Hide {name}"),
            enabled: true,
        },
        MenuItemSpec::Command {
            command: AppCommand::Quit,
            text: format!("Quit {name}"),
            enabled: true,
        },
    ])
}

/// The text of the About box.
pub fn about_text(version: &str) -> String {
    format!("Macoz {version}\n\nA macOS-style dock and menu bar for Windows 11.")
}

#[cfg(test)]
mod menu_spec_tests {
    use super::*;

    #[test]
    fn the_macoz_menu_has_every_command_once_and_no_double_separators() {
        let menu = macoz_menu();
        let commands: Vec<_> = menu
            .iter()
            .filter_map(|m| match m {
                MenuItemSpec::Command { command, .. } => Some(*command),
                MenuItemSpec::Separator => None,
            })
            .collect();
        assert_eq!(commands.len(), 10);
        let mut unique = commands.clone();
        unique.dedup();
        assert_eq!(unique.len(), commands.len());
        assert!(matches!(menu.first(), Some(MenuItemSpec::Command { .. })));
        assert!(matches!(menu.last(), Some(MenuItemSpec::Command { .. })));
        assert!(!menu
            .windows(2)
            .any(|w| w == [MenuItemSpec::Separator, MenuItemSpec::Separator]));
    }

    #[test]
    fn destructive_commands_ask_and_harmless_ones_do_not() {
        for c in [
            MacozCommand::Restart,
            MacozCommand::ShutDown,
            MacozCommand::LogOut,
            MacozCommand::QuitMacoz,
        ] {
            assert!(macoz_confirmation(c).is_some(), "{c:?}");
        }
        for c in [
            MacozCommand::About,
            MacozCommand::OpenSettings,
            MacozCommand::LockScreen,
            MacozCommand::Sleep,
            MacozCommand::OpenLogFolder,
        ] {
            assert!(macoz_confirmation(c).is_none(), "{c:?}");
        }
        // The ones that ask show an ellipsis, except quitting Macoz (which loses nothing of yours).
        let text = |cmd| {
            macoz_menu()
                .into_iter()
                .find_map(|m| match m {
                    MenuItemSpec::Command { command, text, .. } if command == cmd => Some(text),
                    _ => None,
                })
                .unwrap()
        };
        assert!(text(MacozCommand::ShutDown).ends_with('\u{2026}'));
        assert!(!text(MacozCommand::Sleep).ends_with('\u{2026}'));
    }

    #[test]
    fn the_app_menu_names_the_app_and_is_absent_on_the_desktop() {
        let menu = app_menu(Some("Notepad")).unwrap();
        let texts: Vec<_> = menu
            .iter()
            .filter_map(|m| match m {
                MenuItemSpec::Command { text, .. } => Some(text.as_str()),
                MenuItemSpec::Separator => None,
            })
            .collect();
        assert_eq!(texts, ["Hide Notepad", "Quit Notepad"]);
        assert!(app_menu(Some("Desktop")).is_none());
        assert!(app_menu(Some("")).is_none());
        assert!(app_menu(None).is_none());
    }

    #[test]
    fn about_mentions_the_version() {
        assert!(about_text("0.1.0").starts_with("Macoz 0.1.0"));
    }
}

// ---------------------------------------------------------------------------------------
// Naming the app in front
// ---------------------------------------------------------------------------------------

/// A name for the program in front when no installed app matches it: Windows' own host
/// programs get their user-facing names (the Start menu is `StartMenuExperienceHost.exe`),
/// everything else keeps its file name. `title` is the window title, used for UWP frames,
/// whose program (`ApplicationFrameHost`) says nothing.
pub fn friendly_program_name(program: &str, title: &str) -> String {
    match program.to_ascii_lowercase().as_str() {
        "startmenuexperiencehost" => "Start".into(),
        "searchhost" | "searchapp" => "Search".into(),
        "shellexperiencehost" => "Windows Shell".into(),
        "lockapp" => "Lock Screen".into(),
        "textinputhost" => "Text Input".into(),
        "applicationframehost" if !title.trim().is_empty() => title.trim().to_string(),
        // A bare lower-case file name (`notepad`) reads better capitalised, as the app names do.
        _ if program
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-') =>
        {
            let mut chars = program.chars();
            chars
                .next()
                .map(|f| f.to_ascii_uppercase().to_string() + chars.as_str())
                .unwrap_or_default()
        }
        _ => program.to_string(),
    }
}

#[cfg(test)]
mod naming_tests {
    use super::*;

    #[test]
    fn windows_hosts_get_human_names() {
        assert_eq!(
            friendly_program_name("StartMenuExperienceHost", ""),
            "Start"
        );
        assert_eq!(friendly_program_name("SearchHost", ""), "Search");
        assert_eq!(
            friendly_program_name("ApplicationFrameHost", "Calculator"),
            "Calculator"
        );
        assert_eq!(
            friendly_program_name("ApplicationFrameHost", ""),
            "ApplicationFrameHost"
        );
        assert_eq!(friendly_program_name("notepad", "x - Notepad"), "Notepad");
        assert_eq!(friendly_program_name("WINWORD", ""), "WINWORD");
    }
}
