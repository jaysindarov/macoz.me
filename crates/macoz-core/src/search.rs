//! Spotlight's search: fuzzy matching, a private frecency store, and the providers that turn a
//! query into results (apps, calculator and conversions, Settings pages, run command, clipboard
//! history, web). Files come from Windows Search and are merged in by the caller
//! (`merge_files`), because that query is slow and runs off the UI thread. Pure; no I/O except
//! the frecency file's text, which the caller reads and writes.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use crate::calc::{self, Rates};

// ---------------------------------------------------------------------------------------------
// Fuzzy matching
// ---------------------------------------------------------------------------------------------

fn is_boundary(prev: Option<char>, c: char) -> bool {
    match prev {
        None => true,
        Some(p) => !p.is_alphanumeric() || (p.is_lowercase() && c.is_uppercase()),
    }
}

/// How well `query` matches `text`: `None` if its letters do not appear in order, otherwise a
/// score that rewards prefixes, word starts and runs of adjacent letters, and mildly punishes
/// gaps. Case-insensitive.
pub fn fuzzy(query: &str, text: &str) -> Option<i32> {
    let q: Vec<char> = query
        .chars()
        .flat_map(|c| c.to_lowercase())
        .filter(|c| !c.is_whitespace())
        .collect();
    if q.is_empty() {
        return Some(0);
    }
    let t_orig: Vec<char> = text.chars().collect();
    let t: Vec<char> = t_orig.iter().flat_map(|c| c.to_lowercase()).collect();
    // Lower-casing can change the length (rare); fall back to the lower-cased text for bonuses.
    let t_orig = if t_orig.len() == t.len() {
        t_orig
    } else {
        t.clone()
    };
    if q.len() > t.len() {
        return None;
    }
    const NONE: i32 = i32::MIN / 2;
    // best[j]: best score with the current query char matched at text position j.
    let mut prev = vec![NONE; t.len()];
    for (i, &qc) in q.iter().enumerate() {
        let mut cur = vec![NONE; t.len()];
        // Running best of `prev[k] + k` for k up to j-2, for the gap penalty.
        let mut gap_best = NONE;
        for j in 0..t.len() {
            if j >= 2 && prev[j - 2] > NONE {
                gap_best = gap_best.max(prev[j - 2] + (j as i32 - 2));
            }
            if t[j] != qc {
                continue;
            }
            let boundary = is_boundary(if j == 0 { None } else { Some(t_orig[j - 1]) }, t_orig[j]);
            let bonus = if j == 0 {
                18
            } else if boundary {
                12
            } else {
                0
            };
            let score = if i == 0 {
                // Letters skipped before the first match cost little.
                bonus - (j as i32).min(10) / 2
            } else {
                let adjacent = if j >= 1 && prev[j - 1] > NONE {
                    prev[j - 1] + 9
                } else {
                    NONE
                };
                let gapped = if gap_best > NONE {
                    gap_best - (j as i32 - 1) - 1
                } else {
                    NONE
                };
                let best = adjacent.max(gapped);
                if best <= NONE {
                    continue;
                }
                best + bonus
            };
            cur[j] = score;
        }
        prev = cur;
    }
    let best = prev.into_iter().max().filter(|s| *s > NONE)?;
    let ql = q.len() as i32;
    let tl = t.len() as i32;
    let mut score = best + ql * 4 - (tl - ql).min(30) / 3;
    let joined: String = t.iter().collect();
    let qs: String = q.iter().collect();
    if joined == qs {
        score += 220;
    } else if joined.starts_with(&qs) {
        score += 110;
    } else if joined
        .split(|c: char| !c.is_alphanumeric())
        .any(|w| w.starts_with(&qs))
    {
        score += 60;
    }
    // Letters scattered across a long name ("spot" in "ARM64 Native Tools Command Prompt") are
    // not a match anyone meant. Short queries are exempt: they are initials and prefixes.
    if ql >= 3 && score < 3 * ql + 15 {
        return None;
    }
    Some(score)
}

// ---------------------------------------------------------------------------------------------
// Frecency
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Use {
    count: u32,
    last: i64,
}

/// What the user opens, how often and how recently, kept on this PC only (`knowledge.md` #39).
/// Never sent anywhere. Used to put the things you actually open first.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Frecency {
    uses: BTreeMap<String, Use>,
}

const MAX_TRACKED: usize = 600;
const HALF_LIFE_DAYS: f64 = 14.0;

impl Frecency {
    pub fn parse(text: &str) -> Self {
        serde_json::from_str(text).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string(self).unwrap_or_default()
    }

    /// Note that `id` was opened at `now` (Unix seconds).
    pub fn record(&mut self, id: &str, now: i64) {
        let u = self.uses.entry(id.to_string()).or_insert(Use {
            count: 0,
            last: now,
        });
        u.count = u.count.saturating_add(1);
        u.last = now;
        if self.uses.len() > MAX_TRACKED {
            // Forget the stalest.
            let mut by_age: Vec<(String, i64)> =
                self.uses.iter().map(|(k, v)| (k.clone(), v.last)).collect();
            by_age.sort_by_key(|(_, last)| *last);
            for (k, _) in by_age.into_iter().take(self.uses.len() - MAX_TRACKED) {
                self.uses.remove(&k);
            }
        }
    }

    /// 0–100: grows with how often, fades with how long ago (half-life two weeks).
    pub fn score(&self, id: &str, now: i64) -> i32 {
        let Some(u) = self.uses.get(id) else { return 0 };
        let age_days = ((now - u.last).max(0) as f64) / 86_400.0;
        let decay = 0.5_f64.powf(age_days / HALF_LIFE_DAYS);
        ((f64::from(u.count) + 1.0).ln() * 30.0 * decay).min(100.0) as i32
    }

    pub fn len(&self) -> usize {
        self.uses.len()
    }

    pub fn is_empty(&self) -> bool {
        self.uses.is_empty()
    }

    pub fn clear(&mut self) {
        self.uses.clear();
    }
}

// ---------------------------------------------------------------------------------------------
// Results
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    App,
    Calc,
    Convert,
    Setting,
    File,
    Folder,
    Clipboard,
    Command,
    Web,
}

/// What Enter does with a result.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Action {
    Launch(String),
    OpenPath(String),
    OpenUri(String),
    Copy(String),
    Run(String),
    Notice(String),
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchResult {
    /// Stable id for frecency (`app:<aumid>`, `file:<path>`, ...).
    pub id: String,
    pub title: String,
    pub subtitle: String,
    pub kind: Kind,
    pub action: Action,
    pub score: i32,
}

impl SearchResult {
    /// A path a result stands for, if any (for "Reveal in Explorer" and "Copy path").
    pub fn path(&self) -> Option<&str> {
        match &self.action {
            Action::OpenPath(p) => Some(p),
            _ => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AppItem {
    pub aumid: String,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ClipItem {
    pub text: String,
    /// Unix seconds.
    pub time: i64,
}

/// Everything a query can draw on.
#[derive(Clone, Debug, Default)]
pub struct Sources {
    pub apps: Vec<AppItem>,
    pub clipboard: Vec<ClipItem>,
    pub rates: Option<Rates>,
    /// URL with `{}` where the search words go; empty turns the web fallback off.
    pub web_template: String,
}

pub const DEFAULT_WEB_TEMPLATE: &str = "https://duckduckgo.com/?q={}";

// ---------------------------------------------------------------------------------------------
// Settings pages
// ---------------------------------------------------------------------------------------------

struct Setting {
    name: &'static str,
    keywords: &'static str,
    uri: &'static str,
}

const SETTINGS: &[Setting] = &[
    Setting {
        name: "Display",
        keywords: "screen resolution scale brightness night light monitor",
        uri: "ms-settings:display",
    },
    Setting {
        name: "Sound",
        keywords: "volume audio speakers microphone output input",
        uri: "ms-settings:sound",
    },
    Setting {
        name: "Notifications",
        keywords: "alerts focus do not disturb",
        uri: "ms-settings:notifications",
    },
    Setting {
        name: "Focus",
        keywords: "do not disturb quiet hours",
        uri: "ms-settings:quiethours",
    },
    Setting {
        name: "Power & battery",
        keywords: "sleep energy saver battery lid",
        uri: "ms-settings:powersleep",
    },
    Setting {
        name: "Storage",
        keywords: "disk space cleanup drives",
        uri: "ms-settings:storagesense",
    },
    Setting {
        name: "Bluetooth & devices",
        keywords: "pair mouse keyboard printer",
        uri: "ms-settings:bluetooth",
    },
    Setting {
        name: "Printers & scanners",
        keywords: "print",
        uri: "ms-settings:printers",
    },
    Setting {
        name: "Mouse",
        keywords: "pointer cursor scroll click",
        uri: "ms-settings:mouse",
    },
    Setting {
        name: "Touchpad",
        keywords: "gestures scroll tap trackpad",
        uri: "ms-settings:devices-touchpad",
    },
    Setting {
        name: "Network & internet",
        keywords: "wifi ethernet vpn proxy airplane",
        uri: "ms-settings:network",
    },
    Setting {
        name: "Wi-Fi",
        keywords: "wireless network internet",
        uri: "ms-settings:network-wifi",
    },
    Setting {
        name: "VPN",
        keywords: "virtual private network",
        uri: "ms-settings:network-vpn",
    },
    Setting {
        name: "Personalization",
        keywords: "theme colors background wallpaper",
        uri: "ms-settings:personalization",
    },
    Setting {
        name: "Background",
        keywords: "wallpaper desktop picture",
        uri: "ms-settings:personalization-background",
    },
    Setting {
        name: "Colors",
        keywords: "dark mode light mode accent",
        uri: "ms-settings:colors",
    },
    Setting {
        name: "Taskbar",
        keywords: "icons alignment auto hide",
        uri: "ms-settings:taskbar",
    },
    Setting {
        name: "Start",
        keywords: "menu recommended folders",
        uri: "ms-settings:personalization-start",
    },
    Setting {
        name: "Apps & features",
        keywords: "installed programs uninstall",
        uri: "ms-settings:appsfeatures",
    },
    Setting {
        name: "Default apps",
        keywords: "browser file types open with",
        uri: "ms-settings:defaultapps",
    },
    Setting {
        name: "Startup apps",
        keywords: "login boot run at startup",
        uri: "ms-settings:startupapps",
    },
    Setting {
        name: "Accounts",
        keywords: "user profile sign in email",
        uri: "ms-settings:yourinfo",
    },
    Setting {
        name: "Sign-in options",
        keywords: "password pin windows hello fingerprint",
        uri: "ms-settings:signinoptions",
    },
    Setting {
        name: "Time & language",
        keywords: "clock date timezone region",
        uri: "ms-settings:dateandtime",
    },
    Setting {
        name: "Language & region",
        keywords: "keyboard layout input language",
        uri: "ms-settings:regionlanguage",
    },
    Setting {
        name: "Typing",
        keywords: "autocorrect spelling text suggestions",
        uri: "ms-settings:typing",
    },
    Setting {
        name: "Gaming",
        keywords: "game mode xbox captures",
        uri: "ms-settings:gaming-gamebar",
    },
    Setting {
        name: "Accessibility",
        keywords: "narrator magnifier contrast text size",
        uri: "ms-settings:easeofaccess",
    },
    Setting {
        name: "Privacy & security",
        keywords: "permissions camera microphone location",
        uri: "ms-settings:privacy",
    },
    Setting {
        name: "Camera privacy",
        keywords: "webcam access",
        uri: "ms-settings:privacy-webcam",
    },
    Setting {
        name: "Microphone privacy",
        keywords: "mic access",
        uri: "ms-settings:privacy-microphone",
    },
    Setting {
        name: "Location privacy",
        keywords: "gps location services",
        uri: "ms-settings:privacy-location",
    },
    Setting {
        name: "Windows Update",
        keywords: "updates patches restart",
        uri: "ms-settings:windowsupdate",
    },
    Setting {
        name: "Windows Security",
        keywords: "antivirus defender firewall",
        uri: "windowsdefender:",
    },
    Setting {
        name: "About this PC",
        keywords: "system info device name specs version",
        uri: "ms-settings:about",
    },
    Setting {
        name: "Clipboard",
        keywords: "history paste",
        uri: "ms-settings:clipboard",
    },
    Setting {
        name: "Optional features",
        keywords: "windows features add",
        uri: "ms-settings:optionalfeatures",
    },
    Setting {
        name: "Indexing options",
        keywords: "search index windows search",
        uri: "ms-settings:search-permissions",
    },
];

// ---------------------------------------------------------------------------------------------
// Engine
// ---------------------------------------------------------------------------------------------

/// Provider weights: how far a perfect match from this provider outranks one from another.
const W_APP: i32 = 300;
const W_SETTING: i32 = 170;
const W_FILE: i32 = 120;
const W_CLIP: i32 = 90;
const W_CALC: i32 = 2000;
const W_COMMAND: i32 = 1500;
/// The web fallback is always last.
const W_WEB: i32 = -10_000;

pub const MAX_RESULTS: usize = 9;

/// Percent-encode a query for a URL.
pub fn url_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            b' ' => out.push('+'),
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Answer `query`. Files are not included (see `merge_files`).
pub fn search(query: &str, src: &Sources, frecency: &Frecency, now: i64) -> Vec<SearchResult> {
    let q = query.trim();
    if q.is_empty() {
        return Vec::new();
    }
    let mut out: Vec<SearchResult> = Vec::new();

    // ">" runs a command: `> notepad`, `> ping 1.1.1.1`.
    if let Some(cmd) = q.strip_prefix('>') {
        let cmd = cmd.trim();
        if !cmd.is_empty() {
            out.push(SearchResult {
                id: format!("run:{cmd}"),
                title: format!("Run \"{cmd}\""),
                subtitle: "Run command".into(),
                kind: Kind::Command,
                action: Action::Run(cmd.to_string()),
                score: W_COMMAND,
            });
        }
        return out;
    }

    // Calculator and conversions.
    if let Some(conv) = calc::convert_query(q, src.rates.as_ref()) {
        let text = conv.text();
        out.push(SearchResult {
            id: "calc".into(),
            title: text.clone(),
            subtitle: format!("{q} \u{b7} Enter copies"),
            kind: Kind::Convert,
            action: Action::Copy(calc::format_number(conv.value)),
            score: W_CALC,
        });
    } else if calc::is_currency_query(q) {
        out.push(SearchResult {
            id: "calc:rates".into(),
            title: "Currency rates are off".into(),
            subtitle: "Turn on exchange rates in Macoz's settings (sends only the currency codes)"
                .into(),
            kind: Kind::Convert,
            action: Action::Notice("Currency rates are off".into()),
            score: W_CALC,
        });
    } else if let Some(v) = calc::evaluate(q) {
        let text = calc::format_number(v);
        out.push(SearchResult {
            id: "calc".into(),
            title: text.clone(),
            subtitle: format!("{q} = \u{b7} Enter copies"),
            kind: Kind::Calc,
            action: Action::Copy(text),
            score: W_CALC,
        });
    }

    // Apps.
    for app in &src.apps {
        if let Some(s) = fuzzy(q, &app.name) {
            let id = format!("app:{}", app.aumid);
            out.push(SearchResult {
                score: W_APP + s + frecency.score(&id, now),
                id,
                title: app.name.clone(),
                subtitle: "Application".into(),
                kind: Kind::App,
                action: Action::Launch(app.aumid.clone()),
            });
        }
    }

    // Settings pages: the name counts fully, keywords count less.
    for st in SETTINGS {
        let by_name = fuzzy(q, st.name);
        let by_kw = st
            .keywords
            .split(' ')
            .filter_map(|k| (q.chars().count() >= 3).then(|| fuzzy(q, k)).flatten())
            .max()
            .map(|s| s - 40);
        if let Some(s) = by_name.into_iter().chain(by_kw).max() {
            let id = format!("setting:{}", st.uri);
            out.push(SearchResult {
                score: W_SETTING + s + frecency.score(&id, now),
                id,
                title: st.name.to_string(),
                subtitle: "Settings".into(),
                kind: Kind::Setting,
                action: Action::OpenUri(st.uri.to_string()),
            });
        }
    }

    // Clipboard history: `clip` lists the latest; otherwise text that matches, from two letters.
    let lower = q.to_lowercase();
    if lower == "clip" || lower == "clipboard" || lower == "paste" {
        for (i, item) in src.clipboard.iter().take(MAX_RESULTS).enumerate() {
            out.push(clip_result(item, W_CLIP + 1000 - i as i32));
        }
    } else if q.chars().count() >= 2 {
        for item in &src.clipboard {
            if let Some(s) = fuzzy(q, &first_line(&item.text, 120)) {
                out.push(clip_result(item, W_CLIP + s));
            }
        }
    }

    out.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    out.truncate(MAX_RESULTS - 1);

    if !src.web_template.is_empty() {
        out.push(SearchResult {
            id: "web".into(),
            title: format!("Search the web for \"{q}\""),
            subtitle: "Web".into(),
            kind: Kind::Web,
            action: Action::OpenUri(src.web_template.replace("{}", &url_encode(q))),
            score: W_WEB,
        });
    }
    out
}

fn first_line(s: &str, max: usize) -> String {
    let line = s
        .lines()
        .find(|l| !l.trim().is_empty())
        .unwrap_or("")
        .trim();
    line.chars().take(max).collect()
}

fn clip_result(item: &ClipItem, score: i32) -> SearchResult {
    SearchResult {
        id: format!("clip:{}", item.time),
        title: first_line(&item.text, 90),
        subtitle: "Clipboard \u{b7} Enter copies".into(),
        kind: Kind::Clipboard,
        action: Action::Copy(item.text.clone()),
        score,
    }
}

/// A file Windows Search found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileHit {
    pub path: String,
    pub is_folder: bool,
}

/// File name from a path (either slash).
pub fn file_name(path: &str) -> &str {
    path.rsplit(['\\', '/']).next().unwrap_or(path)
}

fn parent_of(path: &str) -> &str {
    path.rsplit_once(['\\', '/']).map_or("", |(p, _)| p)
}

/// Build output, caches and dependency trees match almost every name and bury what the user means.
fn noise_penalty(path: &str) -> i32 {
    const NOISY: [&str; 6] = [
        "\\target\\",
        "\\node_modules\\",
        "\\.git\\",
        "\\appdata\\",
        "\\$recycle.bin\\",
        "\\windows\\winsxs\\",
    ];
    let lower = path.to_lowercase();
    if NOISY.iter().any(|n| lower.contains(n)) {
        250
    } else {
        0
    }
}

/// Add file hits to `results`, keeping the web fallback last and the list within `MAX_RESULTS`.
pub fn merge_files(
    mut results: Vec<SearchResult>,
    query: &str,
    files: &[FileHit],
    frecency: &Frecency,
    now: i64,
) -> Vec<SearchResult> {
    let web = results
        .iter()
        .position(|r| r.kind == Kind::Web)
        .map(|i| results.remove(i));
    for f in files {
        let name = file_name(&f.path);
        let s = fuzzy(query, name).unwrap_or(0);
        let id = format!("file:{}", f.path);
        results.push(SearchResult {
            score: W_FILE + s - noise_penalty(&f.path) + frecency.score(&id, now),
            id,
            title: name.to_string(),
            subtitle: parent_of(&f.path).to_string(),
            kind: if f.is_folder {
                Kind::Folder
            } else {
                Kind::File
            },
            action: Action::OpenPath(f.path.clone()),
        });
    }
    results.sort_by(|a, b| b.score.cmp(&a.score).then_with(|| a.title.cmp(&b.title)));
    results.truncate(MAX_RESULTS - usize::from(web.is_some()));
    results.extend(web);
    results
}

/// The SQL for Windows Search (`SystemIndex`): files and folders whose name contains the words,
/// newest-used first. Quotes are doubled so a name cannot break out of the string.
pub fn files_sql(query: &str, limit: usize) -> Option<String> {
    let words: Vec<String> = query
        .split_whitespace()
        .map(|w| w.replace('\'', "''").replace(['%', '_', '['], ""))
        .filter(|w| !w.is_empty())
        .collect();
    if words.is_empty() || query.trim().chars().count() < 2 {
        return None;
    }
    let cond = words
        .iter()
        .map(|w| format!("System.ItemNameDisplay LIKE '%{w}%'"))
        .collect::<Vec<_>>()
        .join(" AND ");
    Some(format!(
        "SELECT TOP {limit} System.ItemPathDisplay, System.ItemType FROM SystemIndex \
         WHERE {cond} ORDER BY System.DateModified DESC"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn src() -> Sources {
        Sources {
            apps: [
                "Visual Studio Code",
                "Firefox",
                "File Explorer",
                "Windows Terminal",
                "Notepad",
                "Calculator",
            ]
            .iter()
            .map(|n| AppItem {
                aumid: format!("id.{}", n.to_lowercase().replace(' ', "")),
                name: n.to_string(),
            })
            .collect(),
            clipboard: vec![
                ClipItem {
                    text: "https://example.com/long/url".into(),
                    time: 30,
                },
                ClipItem {
                    text: "meeting notes\nsecond line".into(),
                    time: 20,
                },
            ],
            rates: None,
            web_template: DEFAULT_WEB_TEMPLATE.into(),
        }
    }

    fn titles(r: &[SearchResult]) -> Vec<&str> {
        r.iter().map(|r| r.title.as_str()).collect()
    }

    #[test]
    fn letters_must_appear_in_order() {
        assert!(fuzzy("vsc", "Visual Studio Code").is_some());
        assert!(fuzzy("cvs", "Visual Studio Code").is_none());
        assert!(fuzzy("xyz", "Firefox").is_none());
        assert_eq!(fuzzy("", "anything"), Some(0));
    }

    #[test]
    fn prefixes_and_word_starts_beat_scattered_matches() {
        let prefix = fuzzy("fire", "Firefox").unwrap();
        let scattered = fuzzy("fire", "Wildfire Games Renderer").unwrap();
        assert!(prefix > scattered);
        let initials = fuzzy("vsc", "Visual Studio Code").unwrap();
        let loose = fuzzy("vsc", "Advanced Visual Scripting Console x").unwrap();
        assert!(
            initials > loose - 1,
            "initials of words score well: {initials} vs {loose}"
        );
        assert!(fuzzy("notepad", "Notepad").unwrap() > fuzzy("note", "Notepad").unwrap());
    }

    #[test]
    fn case_does_not_matter() {
        assert_eq!(fuzzy("FIREFOX", "Firefox"), fuzzy("firefox", "Firefox"));
    }

    #[test]
    fn typing_an_app_name_puts_it_first() {
        let r = search("fire", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].title, "Firefox");
        assert!(matches!(r[0].action, Action::Launch(_)));
        assert_eq!(r.last().unwrap().kind, Kind::Web, "web fallback is last");
    }

    #[test]
    fn initials_find_apps() {
        let r = search("vsc", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].title, "Visual Studio Code");
        let r = search("wt", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].title, "Windows Terminal");
    }

    #[test]
    fn what_you_open_often_comes_first() {
        let mut f = Frecency::default();
        // "Not" matches Notepad and Notifications; use two apps that both match "f".
        let a = search("fi", &src(), &f, 0);
        let first_before = a[0].title.clone();
        let other = a
            .iter()
            .find(|r| r.kind == Kind::App && r.title != first_before)
            .unwrap()
            .clone();
        for _ in 0..30 {
            f.record(&other.id, 1000);
        }
        let b = search("fi", &src(), &f, 1000);
        assert_eq!(b[0].title, other.title);
    }

    #[test]
    fn frecency_fades_and_stays_bounded() {
        let mut f = Frecency::default();
        for _ in 0..10 {
            f.record("a", 0);
        }
        let fresh = f.score("a", 0);
        let month_later = f.score("a", 30 * 86_400);
        assert!(fresh > month_later && month_later > 0);
        assert!(fresh <= 100);
        assert_eq!(f.score("never", 0), 0);
        for i in 0..700 {
            f.record(&format!("x{i}"), i);
        }
        assert!(f.len() <= 600);
        assert_eq!(Frecency::parse(&f.to_json()), f);
        assert_eq!(Frecency::parse("not json"), Frecency::default());
    }

    #[test]
    fn math_and_conversion_lead_the_list() {
        let r = search("2*(3+4)", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].title, "14");
        assert_eq!(r[0].action, Action::Copy("14".into()));
        let r = search("5 km in miles", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].kind, Kind::Convert);
        assert!(r[0].title.ends_with("mi"));
    }

    #[test]
    fn currency_without_rates_says_so_instead_of_staying_silent() {
        let r = search("100 usd to eur", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].title, "Currency rates are off");
    }

    #[test]
    fn greater_than_runs_a_command() {
        let r = search("> ping 1.1.1.1", &src(), &Frecency::default(), 0);
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].action, Action::Run("ping 1.1.1.1".into()));
        assert!(search(">", &src(), &Frecency::default(), 0).is_empty());
    }

    #[test]
    fn settings_pages_match_by_name_and_by_keyword() {
        let r = search("bluetooth", &src(), &Frecency::default(), 0);
        assert!(r
            .iter()
            .any(|r| r.action == Action::OpenUri("ms-settings:bluetooth".into())));
        let r = search("wallpaper", &src(), &Frecency::default(), 0);
        assert!(
            titles(&r).contains(&"Background"),
            "found by keyword: {:?}",
            titles(&r)
        );
    }

    #[test]
    fn clipboard_history_is_listed_on_request_and_searched_otherwise() {
        let r = search("clip", &src(), &Frecency::default(), 0);
        assert_eq!(r[0].kind, Kind::Clipboard);
        assert_eq!(r[1].title, "meeting notes");
        let r = search("meeting", &src(), &Frecency::default(), 0);
        assert!(r.iter().any(|r| r.kind == Kind::Clipboard));
        let none = search("m", &src(), &Frecency::default(), 0);
        assert!(
            !none.iter().any(|r| r.kind == Kind::Clipboard),
            "one letter is too vague"
        );
    }

    #[test]
    fn web_fallback_encodes_the_query_and_can_be_turned_off() {
        let r = search("rust & c++", &src(), &Frecency::default(), 0);
        let web = r.last().unwrap();
        assert_eq!(
            web.action,
            Action::OpenUri("https://duckduckgo.com/?q=rust+%26+c%2B%2B".into())
        );
        let mut s = src();
        s.web_template.clear();
        assert!(!search("zzzz", &s, &Frecency::default(), 0)
            .iter()
            .any(|r| r.kind == Kind::Web));
    }

    #[test]
    fn build_output_sinks_below_real_files() {
        let files = [
            FileHit {
                path: "C:\\code\\app\\target\\debug\\notes".into(),
                is_folder: true,
            },
            FileHit {
                path: "C:\\Users\\me\\Documents\\notes.txt".into(),
                is_folder: false,
            },
        ];
        let merged = merge_files(Vec::new(), "notes", &files, &Frecency::default(), 0);
        assert_eq!(merged[0].title, "notes.txt");
    }

    #[test]
    fn files_merge_between_results_and_the_web_row() {
        let base = search("report", &src(), &Frecency::default(), 0);
        let files = [
            FileHit {
                path: r"C:\Users\a\Documents\Report 2026.docx".into(),
                is_folder: false,
            },
            FileHit {
                path: r"C:\Users\a\Reports".into(),
                is_folder: true,
            },
        ];
        let merged = merge_files(base, "report", &files, &Frecency::default(), 0);
        assert_eq!(merged.last().unwrap().kind, Kind::Web);
        assert!(merged
            .iter()
            .any(|r| r.kind == Kind::File && r.title == "Report 2026.docx"));
        let folder = merged.iter().find(|r| r.kind == Kind::Folder).unwrap();
        assert_eq!(folder.subtitle, r"C:\Users\a");
        assert!(merged.len() <= MAX_RESULTS);
    }

    #[test]
    fn the_list_never_exceeds_the_limit() {
        let mut s = src();
        s.apps = (0..50)
            .map(|i| AppItem {
                aumid: format!("a{i}"),
                name: format!("App number {i}"),
            })
            .collect();
        assert_eq!(
            search("app", &s, &Frecency::default(), 0).len(),
            MAX_RESULTS
        );
    }

    #[test]
    fn file_sql_escapes_quotes_and_wildcards() {
        let sql = files_sql("o'brien 50%", 10).unwrap();
        assert!(sql.contains("'%o''brien%'"));
        assert!(sql.contains("'%50%'"), "{sql}");
        assert!(!sql.contains("50%%"));
        assert_eq!(files_sql("a", 10), None);
        assert_eq!(files_sql("   ", 10), None);
    }

    #[test]
    fn empty_query_gives_nothing() {
        assert!(search("   ", &src(), &Frecency::default(), 0).is_empty());
    }
}

#[cfg(test)]
mod scatter_tests {
    use super::*;

    #[test]
    fn scattered_letters_do_not_match() {
        assert!(fuzzy("spot", "ARM64 Native Tools Command Prompt for VS 2022").is_none());
        assert!(fuzzy("cal", "Local Security Policy").is_none());
        assert!(fuzzy("spot", "Spotify").is_some());
        assert!(fuzzy("vsc", "Visual Studio Code").is_some());
        assert!(fuzzy("gc", "Google Chrome").is_some());
        assert!(fuzzy("ppt", "PowerPoint").is_some());
    }
}
