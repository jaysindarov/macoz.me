//! Weather for the widget: parsing a forecast, and what the condition code means. The forecast
//! comes from Open-Meteo (no key, no account); Lumen sends only the coordinates the user chose,
//! rounded to 0.1° (`knowledge.md` #38).

use serde::Deserialize;

/// Coarse conditions, enough to pick an icon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Condition {
    Clear,
    PartlyCloudy,
    Cloudy,
    Fog,
    Drizzle,
    Rain,
    Snow,
    Thunder,
}

impl Condition {
    /// From a WMO weather interpretation code.
    pub fn from_wmo(code: u32) -> Self {
        match code {
            0 | 1 => Condition::Clear,
            2 => Condition::PartlyCloudy,
            3 => Condition::Cloudy,
            45 | 48 => Condition::Fog,
            51..=57 => Condition::Drizzle,
            61..=67 | 80..=82 => Condition::Rain,
            71..=77 | 85 | 86 => Condition::Snow,
            95..=99 => Condition::Thunder,
            _ => Condition::Cloudy,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Condition::Clear => "Clear",
            Condition::PartlyCloudy => "Partly cloudy",
            Condition::Cloudy => "Cloudy",
            Condition::Fog => "Fog",
            Condition::Drizzle => "Drizzle",
            Condition::Rain => "Rain",
            Condition::Snow => "Snow",
            Condition::Thunder => "Thunderstorm",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct HourPoint {
    /// 0–23, local to the forecast's location.
    pub hour: u8,
    pub temperature: f32,
    pub condition: Condition,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    pub temperature: f32,
    pub condition: Condition,
    pub hourly: Vec<HourPoint>,
}

#[derive(Deserialize)]
struct Current {
    temperature_2m: f32,
    weather_code: u32,
    time: String,
}

#[derive(Deserialize)]
struct Hourly {
    time: Vec<String>,
    temperature_2m: Vec<f32>,
    weather_code: Vec<u32>,
}

#[derive(Deserialize)]
struct Response {
    current: Current,
    hourly: Hourly,
}

/// Hour (0–23) of an ISO time like `2026-12-02T14:15`.
fn hour_of(iso: &str) -> Option<u8> {
    iso.split('T').nth(1)?.get(..2)?.parse().ok()
}

/// Parse an Open-Meteo `forecast` response into the current conditions and the next
/// `hours` hourly points (starting with the hour after the current one).
pub fn parse_open_meteo(json: &str, hours: usize) -> Option<Weather> {
    let r: Response = serde_json::from_str(json).ok()?;
    let now = r.current.time.get(..13)?; // "2026-12-02T14"
    let start = r
        .hourly
        .time
        .iter()
        .position(|t| t.get(..13) == Some(now))?
        + 1;
    let hourly = (start..r.hourly.time.len().min(start + hours))
        .filter_map(|i| {
            Some(HourPoint {
                hour: hour_of(r.hourly.time.get(i)?)?,
                temperature: *r.hourly.temperature_2m.get(i)?,
                condition: Condition::from_wmo(*r.hourly.weather_code.get(i)?),
            })
        })
        .collect();
    Some(Weather {
        temperature: r.current.temperature_2m,
        condition: Condition::from_wmo(r.current.weather_code),
        hourly,
    })
}

/// `https://api.open-meteo.com/...` for a place, rounded to 0.1° (about 11 km): the service sees
/// a neighbourhood, not a street.
pub fn forecast_url(latitude: f64, longitude: f64, celsius: bool) -> String {
    let round = |v: f64| (v * 10.0).round() / 10.0;
    format!(
        "https://api.open-meteo.com/v1/forecast?latitude={:.1}&longitude={:.1}&current=temperature_2m,weather_code&hourly=temperature_2m,weather_code&forecast_days=2&timezone=auto{}",
        round(latitude),
        round(longitude),
        if celsius { "" } else { "&temperature_unit=fahrenheit" }
    )
}

/// `14°`.
pub fn degrees(t: f32) -> String {
    format!("{}\u{b0}", t.round() as i32)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"latitude":35.9,"longitude":14.4,"current":{"time":"2026-12-02T14:15","interval":900,"temperature_2m":17.4,"weather_code":2},
      "hourly":{"time":["2026-12-02T13:00","2026-12-02T14:00","2026-12-02T15:00","2026-12-02T16:00","2026-12-02T17:00"],
      "temperature_2m":[17.0,17.4,17.1,16.2,15.0],"weather_code":[1,2,3,61,95]}}"#;

    #[test]
    fn parses_current_and_the_hours_after_it() {
        let w = parse_open_meteo(SAMPLE, 3).unwrap();
        assert_eq!(w.temperature, 17.4);
        assert_eq!(w.condition, Condition::PartlyCloudy);
        assert_eq!(w.hourly.len(), 3);
        assert_eq!(
            w.hourly[0],
            HourPoint {
                hour: 15,
                temperature: 17.1,
                condition: Condition::Cloudy
            }
        );
        assert_eq!(w.hourly[1].condition, Condition::Rain);
        assert_eq!(w.hourly[2].condition, Condition::Thunder);
        assert_eq!(
            parse_open_meteo(SAMPLE, 99).unwrap().hourly.len(),
            3,
            "only what exists"
        );
    }

    #[test]
    fn broken_or_mismatched_responses_give_none() {
        assert!(parse_open_meteo("{}", 3).is_none());
        assert!(parse_open_meteo("not json", 3).is_none());
        let later = SAMPLE.replace("2026-12-02T14:15", "2027-01-01T09:00");
        assert!(
            parse_open_meteo(&later, 3).is_none(),
            "current hour not in the hourly list"
        );
    }

    #[test]
    fn wmo_codes_map_to_conditions() {
        assert_eq!(Condition::from_wmo(0), Condition::Clear);
        assert_eq!(Condition::from_wmo(48), Condition::Fog);
        assert_eq!(Condition::from_wmo(55), Condition::Drizzle);
        assert_eq!(Condition::from_wmo(81), Condition::Rain);
        assert_eq!(Condition::from_wmo(73), Condition::Snow);
        assert_eq!(Condition::from_wmo(99), Condition::Thunder);
        assert_eq!(Condition::from_wmo(12345), Condition::Cloudy);
    }

    #[test]
    fn the_request_is_coarse_and_honours_units() {
        let u = forecast_url(35.8997, 14.5146, true);
        assert!(u.contains("latitude=35.9&longitude=14.5"));
        assert!(!u.contains("fahrenheit"));
        assert!(forecast_url(1.0, 2.0, false).contains("fahrenheit"));
        assert_eq!(degrees(17.6), "18\u{b0}");
        assert_eq!(degrees(-0.4), "0\u{b0}");
    }

    #[test]
    fn a_real_open_meteo_response_parses() {
        let json = include_str!("testdata/open_meteo_london.json");
        let w = parse_open_meteo(json, 8).expect("parses");
        assert_eq!(w.hourly.len(), 8);
        assert_eq!(w.hourly[0].hour, 19);
    }
}
