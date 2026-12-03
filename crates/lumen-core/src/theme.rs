//! Dark / light / sunrise-sunset, and the accent colour as Windows stores it
//! (`plan.md` Phase 6). Pure maths: the shell supplies the clock and applies the result.

use crate::config::Appearance;

/// Sunrise and sunset as minutes after local midnight, for a place and a day.
///
/// NOAA's solar position formulas; good to a couple of minutes outside the polar circles.
/// `None` where the sun does not rise or set that day.
pub fn sun_times(
    lat: f32,
    lon: f32,
    year: i32,
    month: u32,
    day: u32,
    utc_offset_min: i32,
) -> Option<(i32, i32)> {
    let n = day_of_year(year, month, day) as f64;
    let (lat, lon) = (f64::from(lat), f64::from(lon));
    let gamma = 2.0 * std::f64::consts::PI / 365.0 * (n - 1.0);
    let eqtime = 229.18
        * (0.000075 + 0.001868 * gamma.cos()
            - 0.032077 * gamma.sin()
            - 0.014615 * (2.0 * gamma).cos()
            - 0.040849 * (2.0 * gamma).sin());
    let decl = 0.006918 - 0.399912 * gamma.cos() + 0.070257 * gamma.sin()
        - 0.006758 * (2.0 * gamma).cos()
        + 0.000907 * (2.0 * gamma).sin()
        - 0.002697 * (3.0 * gamma).cos()
        + 0.00148 * (3.0 * gamma).sin();
    let phi = lat.to_radians();
    // 90.833 degrees: the sun's centre when its upper edge touches the horizon, with refraction.
    let cos_ha = (90.833f64.to_radians().cos() / (phi.cos() * decl.cos())) - phi.tan() * decl.tan();
    if !(-1.0..=1.0).contains(&cos_ha) {
        return None;
    }
    let ha = cos_ha.acos().to_degrees();
    let sunrise_utc = 720.0 - 4.0 * (lon + ha) - eqtime;
    let sunset_utc = 720.0 - 4.0 * (lon - ha) - eqtime;
    let local = |m: f64| (m + f64::from(utc_offset_min)).round() as i32;
    Some((
        local(sunrise_utc).rem_euclid(1440),
        local(sunset_utc).rem_euclid(1440),
    ))
}

fn day_of_year(year: i32, month: u32, day: u32) -> u32 {
    const CUM: [u32; 12] = [0, 31, 59, 90, 120, 151, 181, 212, 243, 273, 304, 334];
    let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
    CUM[(month.clamp(1, 12) - 1) as usize] + day + u32::from(leap && month > 2)
}

/// Should apps be dark right now?
///
/// `system_dark` is what Windows is set to (used by `auto`); `sun` is today's sunrise and
/// sunset for `schedule`, and `now_min` is minutes after local midnight. A schedule with no
/// known sun (no location, polar day) keeps what Windows has.
pub fn wants_dark(
    appearance: Appearance,
    system_dark: bool,
    now_min: i32,
    sun: Option<(i32, i32)>,
) -> bool {
    match appearance {
        Appearance::Light => false,
        Appearance::Dark => true,
        Appearance::Auto => system_dark,
        Appearance::Schedule => match sun {
            Some((rise, set)) if rise <= set => now_min < rise || now_min >= set,
            // Sunrise after sunset in local minutes: the day wraps midnight (far-east zones).
            Some((rise, set)) => now_min >= set && now_min < rise,
            None => system_dark,
        },
    }
}

/// `#rrggbb` (the `#` optional) to red, green, blue.
pub fn parse_hex(text: &str) -> Option<(u8, u8, u8)> {
    let t = text.trim().trim_start_matches('#');
    if t.len() != 6 || !t.is_ascii() {
        return None;
    }
    let v = u32::from_str_radix(t, 16).ok()?;
    Some(((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// The DWORD Windows keeps in `AccentColor` / `AccentColorMenu`: `0xAABBGGRR`, opaque.
pub fn abgr(rgb: (u8, u8, u8)) -> u32 {
    0xFF00_0000 | u32::from(rgb.2) << 16 | u32::from(rgb.1) << 8 | u32::from(rgb.0)
}

/// The 32-byte `AccentPalette`: eight swatches of R, G, B, 0, from light tints to dark shades
/// around the chosen colour (Settings > Personalization > Colours writes the same shape).
pub fn accent_palette(rgb: (u8, u8, u8)) -> [u8; 32] {
    // Position of the chosen colour in the palette is index 3; lighter before, darker after.
    const MIX: [(f32, bool); 8] = [
        (0.60, true),
        (0.40, true),
        (0.20, true),
        (0.0, true),
        (0.15, false),
        (0.30, false),
        (0.45, false),
        (0.60, false),
    ];
    let mut out = [0u8; 32];
    for (i, (amount, lighter)) in MIX.iter().enumerate() {
        let mix = |c: u8| -> u8 {
            let c = f32::from(c);
            let v = if *lighter {
                c + (255.0 - c) * amount
            } else {
                c * (1.0 - amount)
            };
            v.round().clamp(0.0, 255.0) as u8
        };
        out[i * 4] = mix(rgb.0);
        out[i * 4 + 1] = mix(rgb.1);
        out[i * 4 + 2] = mix(rgb.2);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tashkent_midsummer_and_midwinter() {
        // Tashkent 41.3 N, 69.3 E, UTC+5 (solar noon is about 12:24 there, so the sun is up
        // roughly 04:50-19:59 at midsummer and 07:45-16:57 at midwinter; worked by hand).
        let (rise, set) = sun_times(41.3, 69.3, 2026, 6, 21, 300).unwrap();
        assert!((rise - (4 * 60 + 50)).abs() <= 6, "sunrise {rise}");
        assert!((set - (19 * 60 + 59)).abs() <= 6, "sunset {set}");
        let (rise, set) = sun_times(41.3, 69.3, 2026, 12, 21, 300).unwrap();
        assert!((rise - (7 * 60 + 45)).abs() <= 6, "sunrise {rise}");
        assert!((set - (16 * 60 + 57)).abs() <= 6, "sunset {set}");
    }

    #[test]
    fn no_sunrise_in_polar_night() {
        assert!(sun_times(80.0, 0.0, 2026, 12, 21, 0).is_none());
    }

    #[test]
    fn schedule_is_dark_at_night() {
        let sun = Some((6 * 60, 18 * 60));
        assert!(wants_dark(Appearance::Schedule, false, 23 * 60, sun));
        assert!(wants_dark(Appearance::Schedule, false, 3 * 60, sun));
        assert!(!wants_dark(Appearance::Schedule, true, 12 * 60, sun));
        assert!(
            wants_dark(Appearance::Schedule, true, 18 * 60, sun),
            "dark from sunset"
        );
        assert!(
            !wants_dark(Appearance::Schedule, true, 6 * 60, sun),
            "light from sunrise"
        );
        // No location: keep what Windows has.
        assert!(wants_dark(Appearance::Schedule, true, 12 * 60, None));
        assert!(!wants_dark(Appearance::Schedule, false, 3 * 60, None));
    }

    #[test]
    fn fixed_modes_ignore_the_clock() {
        assert!(wants_dark(Appearance::Dark, false, 12 * 60, None));
        assert!(!wants_dark(Appearance::Light, true, 0, None));
        assert!(wants_dark(Appearance::Auto, true, 12 * 60, None));
    }

    #[test]
    fn accent_text_and_dword() {
        assert_eq!(parse_hex("#0a84ff"), Some((10, 132, 255)));
        assert_eq!(parse_hex("0A84FF"), Some((10, 132, 255)));
        assert_eq!(parse_hex("#fff"), None);
        assert_eq!(parse_hex("zzzzzz"), None);
        assert_eq!(abgr((10, 132, 255)), 0xFFFF_840A);
    }

    #[test]
    fn palette_has_the_colour_at_index_three() {
        let p = accent_palette((10, 132, 255));
        assert_eq!(&p[12..16], &[10, 132, 255, 0]);
        assert!(p[0] > p[12], "index 0 is lighter");
        assert!(p[28] < p[12], "index 7 is darker");
        assert_eq!(p.len(), 32);
    }
}
