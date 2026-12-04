//! Automations: small "when this happens, do that" rules (`plan.md` Phase 8, the
//! Shortcuts-equivalent). They live in `%APPDATA%\Macoz\automations.toml`:
//!
//! ```toml
//! [[rule]]
//! name = "Work layout"
//! hotkey = "ctrl+alt+w"
//! do = [ { open = "C:\\Program Files\\Notepad++\\notepad++.exe" }, { snap = "left_half" } ]
//!
//! [[rule]]
//! name = "Dark at night"
//! at = "20:30"            # every day; add  days = ["mon", "tue"]  to limit it
//! do = [ { appearance = "dark" } ]
//!
//! [[rule]]
//! name = "Tidy Slack"
//! when_opened = "slack.exe"
//! do = [ { snap = "right_third" } ]
//! ```
//!
//! This module only parses and decides; the window-manager process carries the actions out. A
//! file with a mistake is refused with the rule and the reason, and the previous rules keep running.
//! There is no "run this command line" action: `open` hands a file, program or web address to
//! Windows the way double-clicking would, and nothing more.

use serde::Deserialize;

use crate::snap::Layout;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Trigger {
    /// A global hotkey (`ctrl+alt+w`).
    Hotkey(String),
    /// A time of day, `minutes` after midnight, on `days` (0 = Monday .. 6 = Sunday; empty = every day).
    At { minutes: u32, days: Vec<u8> },
    /// A program's first window opens (`slack.exe`, lower-case).
    WhenOpened(String),
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    /// A file, program or web address, opened like a double-click would.
    Open(String),
    /// Snap the window in front.
    Snap(Layout),
    /// `true` for dark, `false` for light (changes the Appearance setting).
    Appearance { dark: bool },
    /// Open Mission Control, App Exposé, Launchpad or Search.
    Show(Show),
    /// Pause before the next action, in milliseconds (up to 10 000).
    Wait(u32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Show {
    MissionControl,
    Expose,
    Launchpad,
    Search,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Rule {
    pub name: String,
    pub trigger: Trigger,
    pub actions: Vec<Action>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    #[serde(default)]
    rule: Vec<RawRule>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRule {
    name: String,
    hotkey: Option<String>,
    at: Option<String>,
    days: Option<Vec<String>>,
    when_opened: Option<String>,
    #[serde(rename = "do")]
    actions: Vec<RawAction>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawAction {
    open: Option<String>,
    snap: Option<String>,
    appearance: Option<String>,
    show: Option<String>,
    wait: Option<u32>,
}

pub const MAX_RULES: usize = 50;
pub const MAX_ACTIONS: usize = 20;

fn parse_time(t: &str) -> Option<u32> {
    let (h, m) = t.trim().split_once(':')?;
    let (h, m): (u32, u32) = (h.parse().ok()?, m.parse().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn parse_day(d: &str) -> Option<u8> {
    ["mon", "tue", "wed", "thu", "fri", "sat", "sun"]
        .iter()
        .position(|x| *x == d.trim().to_ascii_lowercase())
        .map(|i| i as u8)
}

fn parse_action(a: RawAction) -> Result<Action, String> {
    let set = [
        a.open.is_some(),
        a.snap.is_some(),
        a.appearance.is_some(),
        a.show.is_some(),
        a.wait.is_some(),
    ];
    if set.iter().filter(|b| **b).count() != 1 {
        return Err("each step has exactly one of open, snap, appearance, show, wait".into());
    }
    if let Some(t) = a.open {
        if t.trim().is_empty() {
            return Err("open needs a file, program or web address".into());
        }
        return Ok(Action::Open(t));
    }
    if let Some(l) = a.snap {
        return Layout::from_name(&l).map(Action::Snap).ok_or_else(|| {
            format!(
                "'{l}' is not a layout; use one of: {}",
                Layout::ALL.map(Layout::name).join(", ")
            )
        });
    }
    if let Some(m) = a.appearance {
        return match m.as_str() {
            "dark" => Ok(Action::Appearance { dark: true }),
            "light" => Ok(Action::Appearance { dark: false }),
            _ => Err(format!("appearance is 'dark' or 'light', not '{m}'")),
        };
    }
    if let Some(s) = a.show {
        return match s.as_str() {
            "mission_control" => Ok(Action::Show(Show::MissionControl)),
            "expose" => Ok(Action::Show(Show::Expose)),
            "launchpad" => Ok(Action::Show(Show::Launchpad)),
            "search" => Ok(Action::Show(Show::Search)),
            _ => Err(format!(
                "'{s}' is not something to show; use mission_control, expose, launchpad or search"
            )),
        };
    }
    let w = a.wait.unwrap_or(0);
    if w > 10_000 {
        return Err("wait is 10 000 ms at most".into());
    }
    Ok(Action::Wait(w))
}

/// Parse the file. The error names the rule at fault.
pub fn parse(text: &str) -> Result<Vec<Rule>, String> {
    // Notepad and PowerShell save a byte-order mark at the start; TOML does not allow one.
    let text = text.trim_start_matches('\u{feff}');
    let file: File = toml::from_str(text).map_err(|e| e.to_string())?;
    if file.rule.len() > MAX_RULES {
        return Err(format!("at most {MAX_RULES} rules"));
    }
    let mut out = Vec::new();
    for raw in file.rule {
        let fail = |why: String| Err(format!("rule '{}': {why}", raw.name));
        let triggers = [
            raw.hotkey.is_some(),
            raw.at.is_some(),
            raw.when_opened.is_some(),
        ];
        if triggers.iter().filter(|b| **b).count() != 1 {
            return fail("needs exactly one of hotkey, at, when_opened".into());
        }
        if raw.days.is_some() && raw.at.is_none() {
            return fail("days only goes with at".into());
        }
        let trigger = if let Some(h) = &raw.hotkey {
            if crate::keys::parse_hotkey(h).is_none() {
                return fail(format!("'{h}' is not a hotkey; try ctrl+alt+w"));
            }
            Trigger::Hotkey(h.clone())
        } else if let Some(t) = &raw.at {
            let Some(minutes) = parse_time(t) else {
                return fail(format!("'{t}' is not a time; use HH:MM"));
            };
            let mut days = Vec::new();
            for d in raw.days.as_deref().unwrap_or(&[]) {
                match parse_day(d) {
                    Some(n) => days.push(n),
                    None => {
                        return fail(format!(
                            "'{d}' is not a day; use mon, tue, wed, thu, fri, sat, sun"
                        ))
                    }
                }
            }
            Trigger::At { minutes, days }
        } else {
            let p = raw
                .when_opened
                .clone()
                .unwrap_or_default()
                .trim()
                .to_ascii_lowercase();
            if p.is_empty() {
                return fail("when_opened needs a program name like slack.exe".into());
            }
            Trigger::WhenOpened(p)
        };
        if raw.actions.is_empty() || raw.actions.len() > MAX_ACTIONS {
            return fail(format!("between 1 and {MAX_ACTIONS} steps"));
        }
        let mut actions = Vec::new();
        for a in raw.actions {
            match parse_action(a) {
                Ok(a) => actions.push(a),
                Err(why) => return fail(why),
            }
        }
        out.push(Rule {
            name: raw.name.clone(),
            trigger,
            actions,
        });
    }
    Ok(out)
}

/// Rules whose time has come: at `minutes` after midnight on `weekday` (0 = Monday), and not yet
/// run in this minute. `last` is the (weekday, minutes) the clock check last handled, so a check
/// that runs twice in a minute, or wakes a minute late after sleep, fires each rule once.
pub fn due(rules: &[Rule], minutes: u32, weekday: u8, last: Option<(u8, u32)>) -> Vec<&Rule> {
    // Minutes passed since the last check (at most a day); a sleeping PC wakes into "now".
    let from = match last {
        Some((d, m)) if (d, m) == (weekday, minutes) => return Vec::new(),
        Some((d, m)) if d == weekday && m < minutes => m + 1,
        _ => minutes,
    };
    rules
        .iter()
        .filter(|r| match &r.trigger {
            Trigger::At { minutes: at, days } => {
                (from..=minutes).contains(at) && (days.is_empty() || days.contains(&weekday))
            }
            _ => false,
        })
        .collect()
}

/// Rules that fire when a program's window opens.
pub fn opened<'a>(rules: &'a [Rule], program_exe: &str) -> Vec<&'a Rule> {
    let p = program_exe
        .rsplit(['\\', '/'])
        .next()
        .unwrap_or(program_exe)
        .to_ascii_lowercase();
    rules
        .iter()
        .filter(|r| matches!(&r.trigger, Trigger::WhenOpened(x) if *x == p))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    const GOOD: &str = r#"
[[rule]]
name = "Work layout"
hotkey = "ctrl+alt+w"
do = [ { open = "notepad.exe" }, { wait = 500 }, { snap = "left_half" } ]

[[rule]]
name = "Dark at night"
at = "20:30"
days = ["Mon", "fri"]
do = [ { appearance = "dark" } ]

[[rule]]
name = "Tidy"
when_opened = "Slack.EXE"
do = [ { snap = "right_third" }, { show = "mission_control" } ]
"#;

    #[test]
    fn a_byte_order_mark_is_ignored() {
        let with_bom = format!("\u{feff}{GOOD}");
        assert_eq!(parse(&with_bom).unwrap().len(), 3);
    }

    #[test]
    fn a_good_file_parses() {
        let r = parse(GOOD).unwrap();
        assert_eq!(r.len(), 3);
        assert_eq!(r[0].trigger, Trigger::Hotkey("ctrl+alt+w".into()));
        assert_eq!(
            r[0].actions,
            vec![
                Action::Open("notepad.exe".into()),
                Action::Wait(500),
                Action::Snap(Layout::LeftHalf)
            ]
        );
        assert_eq!(
            r[1].trigger,
            Trigger::At {
                minutes: 20 * 60 + 30,
                days: vec![0, 4]
            }
        );
        assert_eq!(r[2].trigger, Trigger::WhenOpened("slack.exe".into()));
        assert_eq!(r[2].actions[1], Action::Show(Show::MissionControl));
        assert!(parse("").unwrap().is_empty());
    }

    #[test]
    fn mistakes_name_the_rule_and_the_reason() {
        let bad = |body: &str| parse(&format!("[[rule]]\nname = \"R\"\n{body}")).unwrap_err();
        assert!(bad("hotkey = \"w\"\ndo = [{ wait = 1 }]").contains("not a hotkey"));
        assert!(bad("at = \"25:00\"\ndo = [{ wait = 1 }]").contains("HH:MM"));
        assert!(
            bad("at = \"10:00\"\ndays = [\"funday\"]\ndo = [{ wait = 1 }]").contains("not a day")
        );
        assert!(
            bad("hotkey = \"ctrl+alt+w\"\nat = \"10:00\"\ndo = [{ wait = 1 }]")
                .contains("exactly one")
        );
        assert!(
            bad("hotkey = \"ctrl+alt+w\"\ndays = [\"mon\"]\ndo = [{ wait = 1 }]")
                .contains("days only")
        );
        assert!(bad("hotkey = \"ctrl+alt+w\"\ndo = []").contains("between 1 and"));
        assert!(
            bad("hotkey = \"ctrl+alt+w\"\ndo = [{ snap = \"sideways\" }]").contains("not a layout")
        );
        assert!(
            bad("hotkey = \"ctrl+alt+w\"\ndo = [{ open = \"x\", wait = 1 }]")
                .contains("exactly one")
        );
        assert!(bad("hotkey = \"ctrl+alt+w\"\ndo = [{ wait = 99999 }]").contains("10 000"));
        assert!(
            bad("hotkey = \"ctrl+alt+w\"\ndo = [{ appearance = \"purple\" }]").contains("dark")
        );
        assert!(
            bad("hotkey = \"ctrl+alt+w\"\ndo = [{ run = \"cmd\" }]").contains("run"),
            "unknown steps are refused, not ignored"
        );
    }

    #[test]
    fn timed_rules_fire_once_even_when_the_check_is_late() {
        let rules = parse(GOOD).unwrap();
        let names = |v: Vec<&Rule>| v.into_iter().map(|r| r.name.clone()).collect::<Vec<_>>();
        // Monday 20:30.
        assert_eq!(
            names(due(&rules, 20 * 60 + 30, 0, Some((0, 20 * 60 + 29)))),
            vec!["Dark at night"]
        );
        // Checked again in the same minute: nothing.
        assert!(due(&rules, 20 * 60 + 30, 0, Some((0, 20 * 60 + 30))).is_empty());
        // The PC slept through it and woke at 20:41 the same day: it still runs, once.
        assert_eq!(
            names(due(&rules, 20 * 60 + 41, 0, Some((0, 20 * 60)))),
            vec!["Dark at night"]
        );
        // Tuesday is not a listed day.
        assert!(due(&rules, 20 * 60 + 30, 1, Some((1, 20 * 60 + 29))).is_empty());
        // First check ever (no history): only this very minute counts.
        assert_eq!(
            names(due(&rules, 20 * 60 + 30, 4, None)),
            vec!["Dark at night"]
        );
        assert!(due(&rules, 20 * 60 + 45, 4, None).is_empty());
    }

    #[test]
    fn opened_matches_the_program_file_name_only() {
        let rules = parse(GOOD).unwrap();
        assert_eq!(
            opened(&rules, r"C:\Users\x\AppData\Local\slack\SLACK.exe").len(),
            1
        );
        assert!(opened(&rules, r"C:\x\notslack.exe").is_empty());
        assert!(opened(&rules, "slack").is_empty());
    }
}
