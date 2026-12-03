//! Launchpad: which category an app is in, and the user's arrangement of the app grid —
//! `plan.md` Phase 4. Pure: no I/O, so every rule here is covered by host tests.

use std::collections::BTreeMap;
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::search::fuzzy;

// ---------------------------------------------------------------------------------------------
// Categories
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Category {
    Productivity,
    Social,
    Developer,
    Utilities,
    Entertainment,
    Creativity,
    Other,
}

impl Category {
    pub const ALL: [Category; 7] = [
        Category::Productivity,
        Category::Social,
        Category::Developer,
        Category::Utilities,
        Category::Entertainment,
        Category::Creativity,
        Category::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Category::Productivity => "Productivity & Finance",
            Category::Social => "Social",
            Category::Developer => "Developer Tools",
            Category::Utilities => "Utilities",
            Category::Entertainment => "Entertainment",
            Category::Creativity => "Creativity",
            Category::Other => "Other",
        }
    }

    /// A shorter label for the tab strip.
    pub fn short(self) -> &'static str {
        match self {
            Category::Productivity => "Productivity",
            Category::Developer => "Developer",
            other => other.label(),
        }
    }

    pub fn from_label(label: &str) -> Option<Category> {
        Category::ALL.into_iter().find(|c| c.label() == label)
    }
}

#[derive(Deserialize)]
struct RulesFile {
    category: Vec<CategoryRules>,
    #[serde(default)]
    hint: Vec<Hint>,
}

#[derive(Deserialize)]
struct CategoryRules {
    name: String,
    keywords: Vec<String>,
}

#[derive(Deserialize)]
struct Hint {
    category: String,
    path_contains: Vec<String>,
}

enum Keyword {
    /// Whole words, in order (`"visual studio"`).
    Words(Vec<String>),
    /// A word that starts with this (`"git*"`).
    Prefix(String),
    /// A fragment of the executable's path.
    Path(String),
    /// Text that must appear as written in the name (`"notepad++"`), because splitting it into
    /// words would lose the `++`.
    Raw(String),
}

struct Rules {
    keywords: Vec<(Category, Keyword, i32)>,
    hints: Vec<(Category, Vec<String>)>,
}

fn rules() -> &'static Rules {
    static RULES: OnceLock<Rules> = OnceLock::new();
    RULES.get_or_init(|| {
        let file: RulesFile = toml::from_str(include_str!("../data/categories.toml"))
            .expect("categories.toml is part of the build and must parse");
        let mut keywords = Vec::new();
        for c in &file.category {
            let cat =
                Category::from_label(&c.name).expect("known category name in categories.toml");
            for k in &c.keywords {
                let k = k.to_lowercase();
                let score = k.chars().count() as i32;
                let parsed = if k.contains('\\') {
                    Keyword::Path(k)
                } else if k.contains('+') {
                    Keyword::Raw(k)
                } else if let Some(p) = k.strip_suffix('*') {
                    Keyword::Prefix(p.to_string())
                } else {
                    Keyword::Words(words(&k))
                };
                keywords.push((cat, parsed, score));
            }
        }
        let hints = file
            .hint
            .iter()
            .filter_map(|h| {
                Some((
                    Category::from_label(&h.category)?,
                    h.path_contains.iter().map(|p| p.to_lowercase()).collect(),
                ))
            })
            .collect();
        Rules { keywords, hints }
    })
}

/// Lower-case alphanumeric words (`"Microsoft.WindowsCalculator_8wek!App"` gives
/// `microsoft`, `windowscalculator`, `8wek`, `app`).
fn words(s: &str) -> Vec<String> {
    s.to_lowercase()
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_string)
        .collect()
}

fn contains_run(haystack: &[String], needle: &[String]) -> bool {
    !needle.is_empty() && haystack.windows(needle.len()).any(|w| w == needle)
}

/// Pick a category for an app. `path` is the executable when Windows knows it.
pub fn categorize(name: &str, aumid: &str, path: Option<&str>) -> Category {
    let r = rules();
    let name_lower = name.to_lowercase();
    let name_words = words(name);
    let id_words = words(aumid);
    let path_lower = path.map(str::to_lowercase).unwrap_or_default();
    let mut best: Option<(i32, usize, Category)> = None;
    for (i, (cat, kw, score)) in r.keywords.iter().enumerate() {
        let hit = match kw {
            Keyword::Words(w) => contains_run(&name_words, w) || contains_run(&id_words, w),
            Keyword::Prefix(p) => name_words
                .iter()
                .chain(id_words.iter())
                .any(|w| w.starts_with(p.as_str())),
            Keyword::Path(frag) => path_lower.contains(frag.as_str()),
            Keyword::Raw(text) => name_lower.contains(text.as_str()),
        };
        if hit {
            // Longest keyword wins; the earlier rule wins a tie.
            let better = best.map_or(true, |(s, bi, _)| *score > s || (*score == s && i < bi));
            if better {
                best = Some((*score, i, *cat));
            }
        }
    }
    if let Some((_, _, cat)) = best {
        return cat;
    }
    for (cat, frags) in &r.hints {
        if frags.iter().any(|f| path_lower.contains(f.as_str())) {
            return *cat;
        }
    }
    Category::Other
}

// ---------------------------------------------------------------------------------------------
// The user's arrangement
// ---------------------------------------------------------------------------------------------

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Entry {
    App(String),
    Folder { name: String, apps: Vec<String> },
}

impl Entry {
    /// Does this entry hold the app?
    pub fn holds(&self, aumid: &str) -> bool {
        match self {
            Entry::App(a) => a == aumid,
            Entry::Folder { apps, .. } => apps.iter().any(|a| a == aumid),
        }
    }
}

/// What gets saved to `launchpad.json`.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Arrangement {
    pub items: Vec<Entry>,
    /// Categories the user chose by hand (`aumid` to category label).
    pub overrides: BTreeMap<String, String>,
}

/// An installed app, as far as the arrangement cares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InstalledApp {
    pub aumid: String,
    pub name: String,
    pub path: Option<String>,
}

impl Arrangement {
    pub fn parse(json: &str) -> Self {
        serde_json::from_str(json).unwrap_or_default()
    }

    pub fn to_json(&self) -> String {
        serde_json::to_string_pretty(self).unwrap_or_default()
    }

    /// Bring the arrangement in line with what is installed: apps that vanished leave the grid
    /// (and their folders), new ones join the end in name order, a folder left with one app
    /// dissolves and an empty one disappears.
    pub fn reconcile(&mut self, installed: &[InstalledApp]) {
        let present = |a: &str| installed.iter().any(|i| i.aumid == a);
        let mut seen = std::collections::HashSet::new();
        let mut items = Vec::new();
        for e in std::mem::take(&mut self.items) {
            match e {
                Entry::App(a) => {
                    if present(&a) && seen.insert(a.clone()) {
                        items.push(Entry::App(a));
                    }
                }
                Entry::Folder { name, apps } => {
                    let apps: Vec<String> = apps
                        .into_iter()
                        .filter(|a| present(a) && seen.insert(a.clone()))
                        .collect();
                    match apps.len() {
                        0 => {}
                        1 => items.push(Entry::App(apps.into_iter().next().unwrap_or_default())),
                        _ => items.push(Entry::Folder { name, apps }),
                    }
                }
            }
        }
        let mut fresh: Vec<&InstalledApp> = installed
            .iter()
            .filter(|i| !seen.contains(&i.aumid))
            .collect();
        fresh.sort_by_key(|i| i.name.to_lowercase());
        items.extend(fresh.into_iter().map(|i| Entry::App(i.aumid.clone())));
        self.items = items;
        self.overrides.retain(|a, _| present(a));
    }

    /// The category of `app`: the user's choice, else the rules.
    pub fn category_of(&self, app: &InstalledApp) -> Category {
        self.overrides
            .get(&app.aumid)
            .and_then(|l| Category::from_label(l))
            .unwrap_or_else(|| categorize(&app.name, &app.aumid, app.path.as_deref()))
    }

    pub fn set_category(&mut self, aumid: &str, category: Category) {
        self.overrides
            .insert(aumid.to_string(), category.label().to_string());
    }

    /// Move the entry at `from` so it sits at `to` (an index in the list as it is now).
    pub fn move_entry(&mut self, from: usize, to: usize) {
        if from >= self.items.len() || from == to {
            return;
        }
        let e = self.items.remove(from);
        let to = to.min(self.items.len());
        self.items.insert(to, e);
    }

    /// Drop entry `src` onto entry `dst`: two apps make a new folder, an app dropped on a folder
    /// joins it. Returns the index the result ended up at.
    pub fn merge(&mut self, src: usize, dst: usize) -> Option<usize> {
        if src == dst || src >= self.items.len() || dst >= self.items.len() {
            return None;
        }
        let Entry::App(moving) = self.items[src].clone() else {
            return None; // folders do not nest
        };
        let new_dst = match &mut self.items[dst] {
            Entry::Folder { apps, .. } => {
                apps.push(moving);
                dst
            }
            Entry::App(other) => {
                let other = other.clone();
                self.items[dst] = Entry::Folder {
                    name: "Folder".to_string(),
                    apps: vec![other, moving],
                };
                dst
            }
        };
        self.items.remove(src);
        Some(if src < new_dst { new_dst - 1 } else { new_dst })
    }

    /// Take an app out of folder `folder` and put it in the grid at `to`.
    pub fn take_out(&mut self, folder: usize, aumid: &str, to: usize) {
        let Some(Entry::Folder { apps, .. }) = self.items.get_mut(folder) else {
            return;
        };
        let Some(pos) = apps.iter().position(|a| a == aumid) else {
            return;
        };
        apps.remove(pos);
        if apps.len() == 1 {
            let last = apps.remove(0);
            self.items[folder] = Entry::App(last);
        } else if apps.is_empty() {
            self.items.remove(folder);
        }
        let to = to.min(self.items.len());
        self.items.insert(to, Entry::App(aumid.to_string()));
    }

    pub fn rename_folder(&mut self, folder: usize, name: &str) {
        if let Some(Entry::Folder { name: n, .. }) = self.items.get_mut(folder) {
            let name = name.trim();
            *n = if name.is_empty() {
                "Folder".into()
            } else {
                name.chars().take(40).collect()
            };
        }
    }

    pub fn remove_app(&mut self, aumid: &str) {
        for e in &mut self.items {
            if let Entry::Folder { apps, .. } = e {
                apps.retain(|a| a != aumid);
            }
        }
        self.items
            .retain(|e| !matches!(e, Entry::App(a) if a == aumid));
        self.overrides.remove(aumid);
        self.reconcile_folders();
    }

    fn reconcile_folders(&mut self) {
        let mut out = Vec::new();
        for e in std::mem::take(&mut self.items) {
            match e {
                Entry::Folder { name, apps } if apps.len() >= 2 => {
                    out.push(Entry::Folder { name, apps });
                }
                Entry::Folder { apps, .. } => {
                    out.extend(apps.into_iter().map(Entry::App));
                }
                app => out.push(app),
            }
        }
        self.items = out;
    }
}

// ---------------------------------------------------------------------------------------------
// What the grid shows
// ---------------------------------------------------------------------------------------------

/// One cell of the grid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Cell {
    App(String),
    /// A folder: its index in `Arrangement::items`, name and member apps.
    Folder {
        index: usize,
        name: String,
        apps: Vec<String>,
    },
}

/// Which tab is selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tab {
    All,
    Category(Category),
}

/// The cells for a tab and a search. All with no search shows the user's arrangement, folders
/// included; a category or a search shows a flat list of matching apps (best match first when
/// searching).
pub fn cells(arr: &Arrangement, apps: &[InstalledApp], tab: Tab, query: &str) -> Vec<Cell> {
    let by_id: BTreeMap<&str, &InstalledApp> = apps.iter().map(|a| (a.aumid.as_str(), a)).collect();
    let query = query.trim();
    if !query.is_empty() {
        let mut hits: Vec<(i32, &InstalledApp)> = arr
            .items
            .iter()
            .flat_map(|e| match e {
                Entry::App(a) => vec![a.as_str()],
                Entry::Folder { apps, .. } => apps.iter().map(String::as_str).collect(),
            })
            .filter_map(|id| by_id.get(id).copied())
            .filter(|a| match tab {
                Tab::All => true,
                Tab::Category(c) => arr.category_of(a) == c,
            })
            .filter_map(|a| fuzzy(query, &a.name).map(|s| (s, a)))
            .collect();
        hits.sort_by(|x, y| y.0.cmp(&x.0).then_with(|| x.1.name.cmp(&y.1.name)));
        return hits
            .into_iter()
            .map(|(_, a)| Cell::App(a.aumid.clone()))
            .collect();
    }
    match tab {
        Tab::All => arr
            .items
            .iter()
            .enumerate()
            .filter_map(|(i, e)| match e {
                Entry::App(a) => by_id.contains_key(a.as_str()).then(|| Cell::App(a.clone())),
                Entry::Folder { name, apps } => Some(Cell::Folder {
                    index: i,
                    name: name.clone(),
                    apps: apps.clone(),
                }),
            })
            .collect(),
        Tab::Category(c) => {
            let mut v: Vec<&InstalledApp> =
                apps.iter().filter(|a| arr.category_of(a) == c).collect();
            v.sort_by_key(|a| a.name.to_lowercase());
            v.into_iter().map(|a| Cell::App(a.aumid.clone())).collect()
        }
    }
}

/// How many pages `n` cells need at `per_page` a page (at least one).
pub fn page_count(n: usize, per_page: usize) -> usize {
    n.div_ceil(per_page.max(1)).max(1)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(aumid: &str, name: &str) -> InstalledApp {
        InstalledApp {
            aumid: aumid.into(),
            name: name.into(),
            path: None,
        }
    }

    #[test]
    fn rules_file_parses() {
        let _ = rules();
    }

    /// The exit criterion: categories look sane for the apps most Windows PCs have.
    #[test]
    fn top_apps_land_in_a_sensible_category() {
        use Category::*;
        let cases: &[(&str, &str, Category)] = &[
            ("Microsoft Word", "Microsoft.Office.WINWORD.EXE.15", Productivity),
            ("Excel", "Microsoft.Office.EXCEL.EXE.15", Productivity),
            ("PowerPoint", "Microsoft.Office.POWERPNT.EXE.15", Productivity),
            ("Outlook", "Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookForWindows", Productivity),
            ("Microsoft Teams", "MSTeams_8wekyb3d8bbwe!MSTeams", Productivity),
            ("OneNote", "Microsoft.Office.ONENOTE.EXE.15", Productivity),
            ("Notepad", "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App", Productivity),
            ("Calculator", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", Productivity),
            ("Windows Calculator", "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App", Productivity),
            ("Sticky Notes", "Microsoft.MicrosoftStickyNotes_8wekyb3d8bbwe!App", Productivity),
            ("Microsoft To Do", "Microsoft.Todos_8wekyb3d8bbwe!App", Productivity),
            ("Notion", "Notion.Notion", Productivity),
            ("Slack", "com.squirrel.slack.slack", Productivity),
            ("Zoom", "ZoomVideoCommunications.Zoom", Productivity),
            ("Adobe Acrobat", "Acrobat.exe", Productivity),
            ("OneDrive", "Microsoft.SkyDrive.Desktop", Productivity),
            ("Dropbox", "Dropbox", Productivity),
            ("Obsidian", "md.obsidian", Productivity),
            ("Clock", "Microsoft.WindowsAlarms_8wekyb3d8bbwe!App", Productivity),
            ("Calendar", "microsoft.windowscommunicationsapps_8wekyb3d8bbwe!microsoft.windowslive.calendar", Productivity),
            ("WhatsApp", "5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App", Social),
            ("Telegram", "TelegramMessengerLLP.TelegramDesktop", Social),
            ("Discord", "com.squirrel.Discord.Discord", Social),
            ("Signal", "OpenWhisperSystems.Signal", Social),
            ("LinkedIn", "7EE7776C.LinkedInforWindows_w1wdnht996qgy!App", Social),
            ("Phone Link", "Microsoft.YourPhone_8wekyb3d8bbwe!App", Social),
            ("Instagram", "Facebook.InstagramBeta_8xx8rvfyw5nnt!App", Social),
            ("Visual Studio Code", "Microsoft.VisualStudioCode", Developer),
            ("Visual Studio 2022", "VisualStudio.devenv", Developer),
            ("Windows Terminal", "Microsoft.WindowsTerminal_8wekyb3d8bbwe!App", Developer),
            ("Command Prompt", "Microsoft.Windows.Cmd", Developer),
            ("Windows PowerShell", "Microsoft.WindowsPowerShell", Developer),
            ("Git Bash", "Git.GitBash", Developer),
            ("GitHub Desktop", "GitHubDesktop", Developer),
            ("Docker Desktop", "Docker.DockerDesktop", Developer),
            ("Postman", "Postman.Postman", Developer),
            ("PuTTY", "PuTTY", Developer),
            ("Ubuntu", "CanonicalGroupLimited.Ubuntu_79rhkp1fndgsc!ubuntu", Developer),
            ("IntelliJ IDEA", "JetBrains.IntelliJ", Developer),
            ("PyCharm", "JetBrains.PyCharm", Developer),
            ("Android Studio", "Google.AndroidStudio", Developer),
            ("Python 3.12", "Python.Python.3.12", Developer),
            ("Node.js", "OpenJS.NodeJS", Developer),
            ("Remote Desktop Connection", "Microsoft.RemoteDesktop", Developer),
            ("Registry Editor", "regedit", Developer),
            ("Spotify", "SpotifyAB.SpotifyMusic_zpdnekdrzrea0!Spotify", Entertainment),
            ("Netflix", "4DF9E0F8.Netflix_mcm4njqhnhss8!Netflix.App", Entertainment),
            ("VLC media player", "VideoLAN.VLC", Entertainment),
            ("Steam", "Valve.Steam", Entertainment),
            ("Epic Games Launcher", "EpicGames.EpicGamesLauncher", Entertainment),
            ("Xbox", "Microsoft.GamingApp_8wekyb3d8bbwe!Microsoft.Xbox.App", Entertainment),
            ("Microsoft Solitaire Collection", "Microsoft.MicrosoftSolitaireCollection_8wekyb3d8bbwe!App", Entertainment),
            ("Media Player", "Microsoft.ZuneMusic_8wekyb3d8bbwe!Microsoft.ZuneMusic", Entertainment),
            ("Movies & TV", "Microsoft.ZuneVideo_8wekyb3d8bbwe!Microsoft.ZuneVideo", Entertainment),
            ("Twitch", "Twitch.Twitch", Entertainment),
            ("Prime Video", "AmazonVideo.PrimeVideo_pwbj9vvecjh7j!App", Entertainment),
            ("Disney+", "Disney.37853FC22B2CE_6rarf9sa4v8jt!App", Entertainment),
            ("Minecraft Launcher", "Mojang.MinecraftLauncher", Entertainment),
            ("OBS Studio", "OBSProject.OBSStudio", Entertainment),
            ("Adobe Photoshop", "Adobe.Photoshop", Creativity),
            ("Adobe Illustrator", "Adobe.Illustrator", Creativity),
            ("Adobe Premiere Pro", "Adobe.PremierePro", Creativity),
            ("Adobe Express", "Adobe.CCExpress_ynb6jyjzte8ga!App", Creativity),
            ("Paint", "Microsoft.Paint_8wekyb3d8bbwe!App", Creativity),
            ("Photos", "Microsoft.Windows.Photos_8wekyb3d8bbwe!App", Creativity),
            ("Clipchamp", "Clipchamp.Clipchamp_yxz26nhyzhsrt!App", Creativity),
            ("Figma", "Figma.Figma", Creativity),
            ("Blender", "BlenderFoundation.Blender", Creativity),
            ("GIMP 2", "GIMP.GIMP", Creativity),
            ("Audacity", "Audacity.Audacity", Creativity),
            ("DaVinci Resolve", "Blackmagic.DaVinciResolve", Creativity),
            ("Camera", "Microsoft.WindowsCamera_8wekyb3d8bbwe!App", Creativity),
            ("Settings", "windows.immersivecontrolpanel_cw5n1h2txyewy!microsoft.windows.immersivecontrolpanel", Utilities),
            ("Control Panel", "Microsoft.Windows.ControlPanel", Utilities),
            ("Task Manager", "Microsoft.Windows.TaskManager", Utilities),
            ("File Explorer", "Microsoft.Windows.Explorer", Utilities),
            ("Windows Security", "Microsoft.SecHealthUI_8wekyb3d8bbwe!SecHealthUI", Utilities),
            ("Snipping Tool", "Microsoft.ScreenSketch_8wekyb3d8bbwe!App", Utilities),
            ("Sound Recorder", "Microsoft.WindowsSoundRecorder_8wekyb3d8bbwe!App", Utilities),
            ("Disk Cleanup", "cleanmgr", Utilities),
            ("Device Manager", "devmgmt", Utilities),
            ("Services", "services", Utilities),
            ("Event Viewer", "eventvwr", Developer),
            ("Task Scheduler", "taskschd", Utilities),
            ("Computer Management", "compmgmt", Utilities),
            ("System Information", "msinfo32", Utilities),
            ("7-Zip File Manager", "7-Zip.7zFM", Utilities),
            ("WinRAR", "WinRAR", Utilities),
            ("PowerToys", "Microsoft.PowerToys", Utilities),
            ("CCleaner", "CCleaner", Utilities),
            ("Bitwarden", "Bitwarden.Bitwarden", Utilities),
            ("NordVPN", "NordVPN", Utilities),
            ("TeamViewer", "TeamViewer", Utilities),
            ("Weather", "Microsoft.BingWeather_8wekyb3d8bbwe!App", Utilities),
            ("Maps", "Microsoft.WindowsMaps_8wekyb3d8bbwe!App", Utilities),
            ("Get Help", "Microsoft.GetHelp_8wekyb3d8bbwe!App", Utilities),
            ("Feedback Hub", "Microsoft.WindowsFeedbackHub_8wekyb3d8bbwe!App", Utilities),
            ("Quick Assist", "MicrosoftCorporationII.QuickAssist_8wekyb3d8bbwe!App", Utilities),
            ("Character Map", "charmap", Utilities),
            ("Magnifier", "magnify", Utilities),
        ];
        let mut wrong = Vec::new();
        for (name, id, want) in cases {
            let got = categorize(name, id, None);
            if got != *want {
                wrong.push(format!("{name}: wanted {want:?}, got {got:?}"));
            }
        }
        assert!(
            cases.len() >= 100,
            "keep the table at 100+ apps ({})",
            cases.len()
        );
        assert!(wrong.is_empty(), "miscategorised:\n{}", wrong.join("\n"));
    }

    #[test]
    fn whole_word_matching_does_not_catch_substrings() {
        // "word" must not catch Wordle; "line" is a word, not a substring of "Timeline".
        assert_eq!(
            categorize("Wordle Helper", "x.wordle", None),
            Category::Other
        );
        assert_eq!(
            categorize("Timeline Pro", "x.timeline", None),
            Category::Other
        );
    }

    #[test]
    fn unknown_apps_use_path_hints_then_other() {
        assert_eq!(
            categorize(
                "Mystery",
                "x.mystery",
                Some("C:\\Program Files\\Adobe\\Mystery\\m.exe")
            ),
            Category::Creativity
        );
        assert_eq!(
            categorize(
                "Mystery",
                "x.mystery",
                Some("C:\\Games\\Steam\\steamapps\\common\\m.exe")
            ),
            Category::Entertainment
        );
        assert_eq!(categorize("Mystery", "x.mystery", None), Category::Other);
    }

    #[test]
    fn user_override_beats_rules() {
        let mut arr = Arrangement::default();
        let a = app("Spotify", "Spotify");
        assert_eq!(arr.category_of(&a), Category::Entertainment);
        arr.set_category("Spotify", Category::Social);
        assert_eq!(arr.category_of(&a), Category::Social);
        let back = Arrangement::parse(&arr.to_json());
        assert_eq!(back.category_of(&a), Category::Social);
    }

    fn installed(names: &[&str]) -> Vec<InstalledApp> {
        names.iter().map(|n| app(n, n)).collect()
    }

    #[test]
    fn reconcile_adds_removes_and_dissolves() {
        let mut arr = Arrangement {
            items: vec![
                Entry::App("b".into()),
                Entry::Folder {
                    name: "Work".into(),
                    apps: vec!["x".into(), "y".into(), "gone".into()],
                },
                Entry::App("gone2".into()),
                Entry::App("b".into()),
            ],
            overrides: BTreeMap::from([("gone".to_string(), "Social".to_string())]),
        };
        arr.reconcile(&installed(&["a", "b", "x", "y", "c"]));
        assert_eq!(
            arr.items,
            vec![
                Entry::App("b".into()),
                Entry::Folder {
                    name: "Work".into(),
                    apps: vec!["x".into(), "y".into()]
                },
                Entry::App("a".into()),
                Entry::App("c".into()),
            ]
        );
        assert!(arr.overrides.is_empty());
        // One app left in a folder: it dissolves.
        arr.reconcile(&installed(&["a", "b", "x", "c"]));
        assert!(arr.items.contains(&Entry::App("x".into())));
        assert!(!arr.items.iter().any(|e| matches!(e, Entry::Folder { .. })));
    }

    #[test]
    fn moving_merging_and_taking_out() {
        let mut arr = Arrangement {
            items: ["a", "b", "c", "d"]
                .iter()
                .map(|s| Entry::App(s.to_string()))
                .collect(),
            overrides: BTreeMap::new(),
        };
        arr.move_entry(3, 0);
        assert_eq!(arr.items[0], Entry::App("d".into()));
        // d, a, b, c: drop c on a.
        let at = arr.merge(3, 1).unwrap();
        assert_eq!(at, 1);
        assert_eq!(arr.items.len(), 3);
        assert_eq!(
            arr.items[1],
            Entry::Folder {
                name: "Folder".into(),
                apps: vec!["a".into(), "c".into()]
            }
        );
        // Drop b onto the folder.
        let at = arr.merge(2, 1).unwrap();
        assert_eq!(at, 1);
        assert!(matches!(&arr.items[1], Entry::Folder { apps, .. } if apps.len() == 3));
        // Folders do not nest.
        assert!(arr.merge(1, 0).is_none());
        arr.take_out(1, "b", 0);
        assert_eq!(arr.items[0], Entry::App("b".into()));
        arr.take_out(2, "a", 3);
        // Two apps left became one: the folder dissolved.
        assert!(!arr.items.iter().any(|e| matches!(e, Entry::Folder { .. })));
        assert_eq!(arr.items.len(), 4);
        arr.remove_app("d");
        assert_eq!(arr.items.len(), 3);
    }

    #[test]
    fn rename_folder_trims_and_defaults() {
        let mut arr = Arrangement {
            items: vec![Entry::Folder {
                name: "F".into(),
                apps: vec!["a".into(), "b".into()],
            }],
            overrides: BTreeMap::new(),
        };
        arr.rename_folder(0, "  Games  ");
        assert!(matches!(&arr.items[0], Entry::Folder { name, .. } if name == "Games"));
        arr.rename_folder(0, "   ");
        assert!(matches!(&arr.items[0], Entry::Folder { name, .. } if name == "Folder"));
    }

    #[test]
    fn cells_for_tabs_and_search() {
        let apps = vec![
            app("Spotify", "Spotify"),
            app("Discord", "Discord"),
            app("Steam", "Steam"),
            app("Zed", "Zed Editor"),
        ];
        let mut arr = Arrangement::default();
        arr.reconcile(&apps);
        let all = cells(&arr, &apps, Tab::All, "");
        assert_eq!(all.len(), 4);
        let ent = cells(&arr, &apps, Tab::Category(Category::Entertainment), "");
        assert_eq!(
            ent,
            vec![Cell::App("Spotify".into()), Cell::App("Steam".into())]
        );
        let found = cells(&arr, &apps, Tab::All, "disc");
        assert_eq!(found, vec![Cell::App("Discord".into())]);
        assert!(cells(&arr, &apps, Tab::Category(Category::Social), "spot").is_empty());
        assert_eq!(page_count(0, 35), 1);
        assert_eq!(page_count(35, 35), 1);
        assert_eq!(page_count(36, 35), 2);
    }
}
