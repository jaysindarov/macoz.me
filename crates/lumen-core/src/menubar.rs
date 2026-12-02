//! What the menu bar shows and where: the clock text, the battery item, and the right-aligned
//! row of status items. Pure logic; `lumen-menubar` draws it (`knowledge.md` #32).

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
