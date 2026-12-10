//! What the settings app shows and how it edits `config.toml` (`plan.md` Phase 6).
//!
//! The app is a table of [`Field`]s over the existing [`Config`]: reading and writing go through
//! `toml::Value`, so a field is just a dotted path (`dock.icon_size`) and nothing here knows
//! each struct. A value that would make the config invalid is refused and the old one kept.

use anyhow::{anyhow, bail, Result};
use toml::Value;

use crate::config::Config;

/// A page in the sidebar, in order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Page {
    General,
    Appearance,
    Dock,
    MenuBar,
    Spotlight,
    Windows,
    Panels,
    Restore,
}

impl Page {
    pub const ALL: [Page; 8] = [
        Page::General,
        Page::Appearance,
        Page::Dock,
        Page::MenuBar,
        Page::Spotlight,
        Page::Windows,
        Page::Panels,
        Page::Restore,
    ];

    /// Translation key of the sidebar label.
    pub fn label(self) -> &'static str {
        match self {
            Page::General => "page.general",
            Page::Appearance => "page.appearance",
            Page::Dock => "page.dock",
            Page::MenuBar => "page.menubar",
            Page::Spotlight => "page.spotlight",
            Page::Windows => "page.windows",
            Page::Panels => "page.panels",
            Page::Restore => "page.restore",
        }
    }
}

/// How a field is edited.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    Toggle,
    /// One of a fixed list: (value written to the file, translation key of its label).
    Choice(&'static [(&'static str, &'static str)]),
    Number {
        min: i64,
        max: i64,
        step: i64,
    },
    Text,
    /// A decimal number that may be empty (unset).
    OptionalDecimal,
}

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub page: Page,
    /// Dotted path into the config file.
    pub path: &'static str,
    /// Translation key of the label.
    pub label: &'static str,
    pub kind: Kind,
    /// Takes effect while the surface runs. Others apply at the next start of Macoz.
    pub live: bool,
}

const fn f(page: Page, path: &'static str, label: &'static str, kind: Kind, live: bool) -> Field {
    Field {
        page,
        path,
        label,
        kind,
        live,
    }
}

const APPEARANCE: &[(&str, &str)] = &[
    ("auto", "opt.auto"),
    ("light", "opt.light"),
    ("dark", "opt.dark"),
    ("schedule", "opt.schedule"),
];
const LANGUAGE: &[(&str, &str)] = &[
    ("auto", "opt.auto"),
    ("en", "opt.english"),
    ("uz", "opt.uzbek"),
];
const ANIMATIONS: &[(&str, &str)] = &[("auto", "opt.auto"), ("on", "opt.on"), ("off", "opt.off")];
const MONITOR: &[(&str, &str)] = &[("primary", "opt.primary"), ("focused", "opt.focused")];
const BACKDROP: &[(&str, &str)] = &[
    ("none", "opt.none"),
    ("mica", "opt.mica"),
    ("acrylic", "opt.acrylic"),
    ("tabbed", "opt.tabbed"),
];
const CORNER: &[(&str, &str)] = &[
    ("none", "opt.none"),
    ("mission_control", "opt.mission_control"),
    ("expose", "opt.expose"),
    ("launchpad", "opt.launchpad"),
    ("search", "opt.search"),
];

pub static FIELDS: &[Field] = &[
    f(
        Page::General,
        "general.start_at_login",
        "f.start_at_login",
        Kind::Toggle,
        false,
    ),
    f(
        Page::General,
        "general.language",
        "f.language",
        Kind::Choice(LANGUAGE),
        false,
    ),
    f(
        Page::General,
        "general.animations",
        "f.animations",
        Kind::Choice(ANIMATIONS),
        false,
    ),
    f(
        Page::Appearance,
        "general.appearance",
        "f.appearance",
        Kind::Choice(APPEARANCE),
        true,
    ),
    f(
        Page::Appearance,
        "general.accent",
        "f.accent",
        Kind::Text,
        true,
    ),
    f(
        Page::Appearance,
        "general.apply_to_windows",
        "f.apply_to_windows",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Appearance,
        "general.latitude",
        "f.latitude",
        Kind::OptionalDecimal,
        true,
    ),
    f(
        Page::Appearance,
        "general.longitude",
        "f.longitude",
        Kind::OptionalDecimal,
        true,
    ),
    f(
        Page::Appearance,
        "general.system_cursors",
        "f.system_cursors",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Appearance,
        "general.system_sounds",
        "f.system_sounds",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Appearance,
        "general.wallpaper",
        "f.wallpaper",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Appearance,
        "general.macoz_icons",
        "f.macoz_icons",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Appearance,
        "general.folder_icons_everywhere",
        "f.folder_icons_everywhere",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Appearance,
        "general.finder",
        "f.finder",
        Kind::Toggle,
        true,
    ),
    f(Page::Dock, "dock.enabled", "f.enabled", Kind::Toggle, false),
    f(
        Page::Dock,
        "dock.icon_size",
        "f.icon_size",
        Kind::Number {
            min: 32,
            max: 128,
            step: 4,
        },
        true,
    ),
    f(
        Page::Dock,
        "dock.magnification",
        "f.magnification",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Dock,
        "dock.magnified_size",
        "f.magnified_size",
        Kind::Number {
            min: 48,
            max: 192,
            step: 4,
        },
        true,
    ),
    f(
        Page::Dock,
        "dock.autohide",
        "f.autohide",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Dock,
        "dock.show_recents",
        "f.show_recents",
        Kind::Toggle,
        true,
    ),
    f(
        Page::Dock,
        "dock.monitor",
        "f.monitor",
        Kind::Choice(MONITOR),
        true,
    ),
    f(
        Page::MenuBar,
        "menubar.enabled",
        "f.enabled",
        Kind::Toggle,
        false,
    ),
    f(
        Page::MenuBar,
        "menubar.tray_mirror",
        "f.tray_mirror",
        Kind::Toggle,
        false,
    ),
    f(
        Page::MenuBar,
        "menubar.autohide",
        "f.autohide",
        Kind::Toggle,
        true,
    ),
    f(
        Page::MenuBar,
        "menubar.monitor",
        "f.monitor",
        Kind::Choice(MONITOR),
        true,
    ),
    f(
        Page::Spotlight,
        "spotlight.enabled",
        "f.enabled",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Spotlight,
        "spotlight.hotkey",
        "f.hotkey",
        Kind::Text,
        false,
    ),
    f(
        Page::Spotlight,
        "spotlight.launchpad_hotkey",
        "f.launchpad_hotkey",
        Kind::Text,
        false,
    ),
    f(
        Page::Spotlight,
        "spotlight.web_search_url",
        "f.web_search_url",
        Kind::Text,
        false,
    ),
    f(
        Page::Spotlight,
        "spotlight.currency_rates",
        "f.currency_rates",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Spotlight,
        "spotlight.clipboard_history",
        "f.clipboard_history",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Spotlight,
        "spotlight.learn_from_usage",
        "f.learn_from_usage",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.enabled",
        "f.enabled",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.snap_hotkeys",
        "f.snap_hotkeys",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.drag_to_snap",
        "f.drag_to_snap",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.gap",
        "f.gap",
        Kind::Number {
            min: 0,
            max: 40,
            step: 2,
        },
        false,
    ),
    f(
        Page::Windows,
        "windows.recolor_titlebars",
        "f.recolor_titlebars",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.backdrop",
        "f.backdrop",
        Kind::Choice(BACKDROP),
        false,
    ),
    f(
        Page::Windows,
        "windows.traffic_lights",
        "f.traffic_lights",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.switcher",
        "f.switcher",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.takeover_alt_tab",
        "f.takeover_alt_tab",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.gestures",
        "f.gestures",
        Kind::Toggle,
        false,
    ),
    f(
        Page::Windows,
        "windows.corner_top_left",
        "f.corner_top_left",
        Kind::Choice(CORNER),
        false,
    ),
    f(
        Page::Windows,
        "windows.corner_top_right",
        "f.corner_top_right",
        Kind::Choice(CORNER),
        false,
    ),
    f(
        Page::Windows,
        "windows.corner_bottom_left",
        "f.corner_bottom_left",
        Kind::Choice(CORNER),
        false,
    ),
    f(
        Page::Windows,
        "windows.corner_bottom_right",
        "f.corner_bottom_right",
        Kind::Choice(CORNER),
        false,
    ),
    f(
        Page::Panels,
        "panels.enabled",
        "f.enabled",
        Kind::Toggle,
        false,
    ),
];

pub fn fields_of(page: Page) -> impl Iterator<Item = &'static Field> {
    FIELDS.iter().filter(move |f| f.page == page)
}

/// A value as the settings app handles it.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Bool(bool),
    Int(i64),
    Text(String),
    /// An unset optional.
    Unset,
}

fn lookup<'a>(root: &'a Value, path: &str) -> Option<&'a Value> {
    path.split('.').try_fold(root, |v, part| v.get(part))
}

pub fn get(config: &Config, path: &str) -> Setting {
    let Ok(root) = Value::try_from(config) else {
        return Setting::Unset;
    };
    match lookup(&root, path) {
        Some(Value::Boolean(b)) => Setting::Bool(*b),
        Some(Value::Integer(i)) => Setting::Int(*i),
        Some(Value::Float(x)) => Setting::Text(trim_float(*x)),
        Some(Value::String(s)) => Setting::Text(s.clone()),
        _ => Setting::Unset,
    }
}

fn trim_float(x: f64) -> String {
    let s = format!("{x:.4}");
    s.trim_end_matches('0').trim_end_matches('.').to_string()
}

/// Write `value` at `path`. The result must still parse as a [`Config`]; if not, the config is
/// left as it was and the error says why.
pub fn set(config: &mut Config, path: &str, value: Setting) -> Result<()> {
    let mut root = Value::try_from(&*config).map_err(|e| anyhow!("reading the settings: {e}"))?;
    let (parents, leaf) = path
        .rsplit_once('.')
        .ok_or_else(|| anyhow!("bad path {path}"))?;
    let table = parents
        .split('.')
        .try_fold(&mut root, |v, part| v.get_mut(part))
        .and_then(Value::as_table_mut)
        .ok_or_else(|| anyhow!("no such section {parents}"))?;
    let field = FIELDS.iter().find(|f| f.path == path);
    match (value, field.map(|f| f.kind)) {
        (Setting::Unset, _) => {
            table.remove(leaf);
        }
        (Setting::Bool(b), _) => {
            table.insert(leaf.into(), Value::Boolean(b));
        }
        (Setting::Int(i), _) => {
            table.insert(leaf.into(), Value::Integer(i));
        }
        (Setting::Text(t), Some(Kind::OptionalDecimal)) => {
            let t = t.trim();
            if t.is_empty() {
                table.remove(leaf);
            } else {
                let x: f64 = t.parse().map_err(|_| anyhow!("not a number: {t}"))?;
                table.insert(leaf.into(), Value::Float(x));
            }
        }
        (Setting::Text(t), _) => {
            table.insert(leaf.into(), Value::String(t));
        }
    }
    let next: Config = root
        .try_into()
        .map_err(|e| anyhow!("that value is not allowed: {e}"))?;
    validate(&next)?;
    *config = next;
    Ok(())
}

/// Checks beyond what the types say.
pub fn validate(c: &Config) -> Result<()> {
    if !c.general.accent.is_empty() && crate::theme::parse_hex(&c.general.accent).is_none() {
        bail!("the accent colour must look like #0a84ff");
    }
    if let Some(lat) = c.general.latitude {
        if !(-90.0..=90.0).contains(&lat) {
            bail!("latitude is between -90 and 90");
        }
    }
    if let Some(lon) = c.general.longitude {
        if !(-180.0..=180.0).contains(&lon) {
            bail!("longitude is between -180 and 180");
        }
    }
    for key in [&c.spotlight.hotkey, &c.spotlight.launchpad_hotkey] {
        if !key.is_empty() && crate::keys::parse_hotkey(key).is_none() {
            bail!("'{key}' is not a hotkey; try ctrl+space");
        }
    }
    Ok(())
}

/// Put every field of `page` back to its default.
pub fn reset_page(config: &mut Config, page: Page) {
    let defaults = Config::default();
    for fld in fields_of(page) {
        let _ = set_from(config, &defaults, fld.path);
    }
}

fn set_from(config: &mut Config, from: &Config, path: &str) -> Result<()> {
    let v = get(from, path);
    set(config, path, v)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_field_exists_in_the_config() {
        let c = Config::default();
        for fld in FIELDS {
            let v = get(&c, fld.path);
            let optional = matches!(fld.kind, Kind::OptionalDecimal);
            assert!(
                optional || v != Setting::Unset,
                "{} is not in the config",
                fld.path
            );
        }
    }

    #[test]
    fn toggles_numbers_and_choices_round_trip() {
        let mut c = Config::default();
        set(&mut c, "dock.icon_size", Setting::Int(80)).unwrap();
        assert_eq!(c.dock.icon_size, 80);
        set(&mut c, "dock.magnification", Setting::Bool(false)).unwrap();
        assert!(!c.dock.magnification);
        set(
            &mut c,
            "windows.corner_top_right",
            Setting::Text("expose".into()),
        )
        .unwrap();
        assert_eq!(
            c.windows.corner_top_right,
            crate::config::CornerAction::Expose
        );
        set(
            &mut c,
            "general.appearance",
            Setting::Text("schedule".into()),
        )
        .unwrap();
        assert_eq!(c.general.appearance, crate::config::Appearance::Schedule);
    }

    #[test]
    fn bad_values_are_refused_and_nothing_changes() {
        let mut c = Config::default();
        let before = c.general.appearance;
        assert!(set(&mut c, "general.appearance", Setting::Text("purple".into())).is_err());
        assert_eq!(c.general.appearance, before);
        assert!(set(&mut c, "general.accent", Setting::Text("red".into())).is_err());
        assert!(c.general.accent.is_empty());
        assert!(set(&mut c, "spotlight.hotkey", Setting::Text("space".into())).is_err());
        assert!(set(&mut c, "general.latitude", Setting::Text("123".into())).is_err());
        assert_eq!(c.general.latitude, None);
    }

    #[test]
    fn optional_decimals_can_be_set_and_cleared() {
        let mut c = Config::default();
        set(&mut c, "general.latitude", Setting::Text("41.3".into())).unwrap();
        assert_eq!(c.general.latitude, Some(41.3));
        assert_eq!(get(&c, "general.latitude"), Setting::Text("41.3".into()));
        set(&mut c, "general.latitude", Setting::Text("  ".into())).unwrap();
        assert_eq!(c.general.latitude, None);
    }

    #[test]
    fn reset_page_restores_defaults_only_there() {
        let mut c = Config::default();
        set(&mut c, "dock.icon_size", Setting::Int(100)).unwrap();
        set(&mut c, "menubar.autohide", Setting::Bool(true)).unwrap();
        reset_page(&mut c, Page::Dock);
        assert_eq!(c.dock.icon_size, Config::default().dock.icon_size);
        assert!(c.menubar.autohide, "other pages keep their values");
    }

    #[test]
    fn pinned_apps_survive_edits() {
        let mut c = Config::default();
        c.dock.pinned = vec!["A".into(), "B".into()];
        set(&mut c, "dock.autohide", Setting::Bool(true)).unwrap();
        assert_eq!(c.dock.pinned, vec!["A".to_string(), "B".to_string()]);
    }
}
