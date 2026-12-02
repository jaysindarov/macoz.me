//! The Notification Center's notification list: grouping by app, relative times, layout,
//! hit-testing and the per-app counts the dock shows as badges. Pure logic (`knowledge.md` #37).

use std::collections::BTreeMap;

use crate::panels::Box2;

/// Whether Windows lets Lumen read notifications.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Access {
    #[default]
    Unknown,
    Allowed,
    /// The user (or a policy) said no.
    Denied,
    /// Not asked yet.
    Unspecified,
    /// This build cannot ask: no package identity, or an old Windows.
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notification {
    pub id: u32,
    /// AppUserModelID of the app that posted it.
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    /// Seconds since the Unix epoch.
    pub time: i64,
}

/// One app's notifications, newest first.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub app_id: String,
    pub app_name: String,
    pub items: Vec<Notification>,
}

/// Group by app, newest notification first within a group and the group with the newest
/// notification first overall.
pub fn group_by_app(notifications: &[Notification]) -> Vec<Group> {
    let mut groups: Vec<Group> = Vec::new();
    for n in notifications {
        match groups.iter_mut().find(|g| g.app_id == n.app_id) {
            Some(g) => g.items.push(n.clone()),
            None => groups.push(Group {
                app_id: n.app_id.clone(),
                app_name: n.app_name.clone(),
                items: vec![n.clone()],
            }),
        }
    }
    for g in &mut groups {
        g.items.sort_by_key(|n| std::cmp::Reverse(n.time));
    }
    groups.sort_by_key(|g| std::cmp::Reverse(g.items.first().map_or(0, |n| n.time)));
    groups
}

/// `now`, `5m ago`, `2h ago`, `3d ago`.
pub fn relative_time(now: i64, then: i64) -> String {
    let secs = (now - then).max(0);
    match secs {
        0..=59 => "now".into(),
        60..=3599 => format!("{}m ago", secs / 60),
        3600..=86_399 => format!("{}h ago", secs / 3600),
        _ => format!("{}d ago", secs / 86_400),
    }
}

/// Unread count per app, for the dock badges.
pub fn counts_by_app(notifications: &[Notification]) -> BTreeMap<String, u32> {
    let mut counts = BTreeMap::new();
    for n in notifications {
        *counts.entry(n.app_id.clone()).or_insert(0) += 1;
    }
    counts
}

/// Does a dock item with this app ID own notifications posted under `posted_as`? Windows apps
/// post under their AppUserModelID; classic apps sometimes under a name derived from it.
pub fn badge_matches(dock_app_id: &str, posted_as: &str) -> bool {
    let (a, b) = (
        dock_app_id.to_ascii_lowercase(),
        posted_as.to_ascii_lowercase(),
    );
    a == b || (!a.is_empty() && !b.is_empty() && (a.ends_with(&b) || b.ends_with(&a)))
}

/// The red badge text: the count, capped.
pub fn badge_text(count: u32) -> String {
    if count > 99 {
        "99+".into()
    } else {
        count.to_string()
    }
}

// --- layout ---------------------------------------------------------------------------------

pub const NC_WIDTH: f32 = 380.0;
const PAD: f32 = 12.0;
const HEADER_H: f32 = 36.0;
const GROUP_HEADER_H: f32 = 26.0;
const CARD_H: f32 = 62.0;
const MORE_H: f32 = 26.0;
const GAP: f32 = 8.0;
/// Notifications shown for a collapsed group.
const COLLAPSED_SHOWN: usize = 1;

/// What a click in the notification part of the panel means.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum NcAction {
    ToggleFocus,
    ClearAll,
    ClearApp(String),
    Dismiss(u32),
    /// Open the app that posted it, and dismiss it.
    OpenSource(u32),
    ToggleGroup(String),
    RequestAccess,
    OpenSettings(&'static str),
}

#[derive(Clone, Debug, PartialEq)]
pub enum NcShape {
    Title(String),
    FocusToggle {
        on: bool,
    },
    ClearAllButton,
    GroupHeader {
        name: String,
        count: usize,
    },
    GroupClear,
    Card {
        title: String,
        body: String,
        time: String,
        stacked: bool,
    },
    CardDismiss,
    More {
        text: String,
    },
    Message {
        text: String,
    },
    Button {
        text: String,
    },
}

#[derive(Clone, Debug, PartialEq)]
pub struct NcElement {
    pub bounds: Box2,
    pub shape: NcShape,
    pub action: Option<NcAction>,
}

#[derive(Clone, Debug, Default)]
pub struct NcModel {
    pub access: Access,
    pub notifications: Vec<Notification>,
    /// Apps whose group is expanded to show every notification.
    pub expanded: Vec<String>,
    pub focus: bool,
}

/// Lay the notification section out from `top`. Returns the elements and the y where it ends.
pub fn layout_notifications(m: &NcModel, now: i64, top: f32) -> (Vec<NcElement>, f32) {
    let inner = NC_WIDTH - 2.0 * PAD;
    let mut out = Vec::new();
    let mut y = top;
    out.push(NcElement {
        bounds: Box2::new(PAD, y, inner - 150.0, HEADER_H),
        shape: NcShape::Title("Notifications".into()),
        action: None,
    });
    out.push(NcElement {
        bounds: Box2::new(NC_WIDTH - PAD - 150.0, y + 4.0, 70.0, 28.0),
        shape: NcShape::FocusToggle { on: m.focus },
        action: Some(NcAction::ToggleFocus),
    });
    if m.access == Access::Allowed && !m.notifications.is_empty() {
        out.push(NcElement {
            bounds: Box2::new(NC_WIDTH - PAD - 72.0, y + 4.0, 72.0, 28.0),
            shape: NcShape::ClearAllButton,
            action: Some(NcAction::ClearAll),
        });
    }
    y += HEADER_H + 4.0;

    let message =
        |out: &mut Vec<NcElement>, y: &mut f32, text: &str, button: Option<(&str, NcAction)>| {
            out.push(NcElement {
                bounds: Box2::new(PAD, *y, inner, 44.0),
                shape: NcShape::Message { text: text.into() },
                action: None,
            });
            *y += 48.0;
            if let Some((label, action)) = button {
                out.push(NcElement {
                    bounds: Box2::new(PAD, *y, inner, 32.0),
                    shape: NcShape::Button { text: label.into() },
                    action: Some(action),
                });
                *y += 36.0;
            }
        };
    match m.access {
        Access::Allowed => {}
        Access::Unspecified | Access::Unknown => {
            message(
                &mut out,
                &mut y,
                "Lumen needs your permission to show Windows notifications here.",
                Some(("Allow Notification Access", NcAction::RequestAccess)),
            );
            return (out, y);
        }
        Access::Denied => {
            message(
                &mut out,
                &mut y,
                "Notification access is turned off for Lumen, by you or by your organisation.",
                Some((
                    "Open Privacy Settings",
                    NcAction::OpenSettings("ms-settings:privacy-notifications"),
                )),
            );
            return (out, y);
        }
        Access::Unavailable => {
            message(
                &mut out,
                &mut y,
                "Notifications need the Lumen package, which is not installed.",
                None,
            );
            return (out, y);
        }
    }
    if m.notifications.is_empty() {
        message(&mut out, &mut y, "No Notifications", None);
        return (out, y);
    }

    for g in group_by_app(&m.notifications) {
        let open = m.expanded.contains(&g.app_id);
        out.push(NcElement {
            bounds: Box2::new(PAD, y, inner - 28.0, GROUP_HEADER_H),
            shape: NcShape::GroupHeader {
                name: g.app_name.clone(),
                count: g.items.len(),
            },
            action: Some(NcAction::ToggleGroup(g.app_id.clone())),
        });
        out.push(NcElement {
            bounds: Box2::new(NC_WIDTH - PAD - 28.0, y, 28.0, GROUP_HEADER_H),
            shape: NcShape::GroupClear,
            action: Some(NcAction::ClearApp(g.app_id.clone())),
        });
        y += GROUP_HEADER_H + 2.0;
        let shown = if open {
            g.items.len()
        } else {
            COLLAPSED_SHOWN.min(g.items.len())
        };
        for (i, n) in g.items.iter().take(shown).enumerate() {
            let stacked = !open && g.items.len() > 1 && i == 0;
            out.push(NcElement {
                bounds: Box2::new(PAD, y, inner, CARD_H),
                shape: NcShape::Card {
                    title: n.title.clone(),
                    body: n.body.clone(),
                    time: relative_time(now, n.time),
                    stacked,
                },
                action: Some(NcAction::OpenSource(n.id)),
            });
            out.push(NcElement {
                bounds: Box2::new(NC_WIDTH - PAD - 26.0, y + 4.0, 22.0, 22.0),
                shape: NcShape::CardDismiss,
                action: Some(NcAction::Dismiss(n.id)),
            });
            y += CARD_H + 4.0;
        }
        if !open && g.items.len() > 1 {
            out.push(NcElement {
                bounds: Box2::new(PAD, y, inner, MORE_H),
                shape: NcShape::More {
                    text: format!("Show {} more", g.items.len() - 1),
                },
                action: Some(NcAction::ToggleGroup(g.app_id.clone())),
            });
            y += MORE_H;
        } else if open && g.items.len() > 1 {
            out.push(NcElement {
                bounds: Box2::new(PAD, y, inner, MORE_H),
                shape: NcShape::More {
                    text: "Show less".into(),
                },
                action: Some(NcAction::ToggleGroup(g.app_id.clone())),
            });
            y += MORE_H;
        }
        y += GAP;
    }
    (out, y)
}

/// The action under (`x`, `y`): later elements (dismiss crosses) sit above earlier (cards).
pub fn nc_hit(elements: &[NcElement], x: f32, y: f32) -> Option<NcAction> {
    elements
        .iter()
        .rev()
        .find(|e| e.bounds.contains(x, y) && e.action.is_some())
        .and_then(|e| e.action.clone())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn n(id: u32, app: &str, time: i64) -> Notification {
        Notification {
            id,
            app_id: app.into(),
            app_name: app.to_uppercase(),
            title: format!("t{id}"),
            body: "b".into(),
            time,
        }
    }

    fn sample() -> Vec<Notification> {
        vec![
            n(1, "mail", 100),
            n(2, "chat", 300),
            n(3, "mail", 200),
            n(4, "mail", 50),
        ]
    }

    #[test]
    fn groups_by_app_newest_first() {
        let g = group_by_app(&sample());
        assert_eq!(
            g.iter().map(|g| g.app_id.as_str()).collect::<Vec<_>>(),
            ["chat", "mail"]
        );
        assert_eq!(
            g[1].items.iter().map(|n| n.id).collect::<Vec<_>>(),
            [3, 1, 4]
        );
    }

    #[test]
    fn times_read_naturally() {
        assert_eq!(relative_time(1000, 990), "now");
        assert_eq!(relative_time(1000, 1000 - 300), "5m ago");
        assert_eq!(relative_time(10_000, 10_000 - 7300), "2h ago");
        assert_eq!(relative_time(1_000_000, 1_000_000 - 3 * 86_400), "3d ago");
        assert_eq!(relative_time(5, 10), "now");
    }

    #[test]
    fn badges_count_per_app_and_cap() {
        let c = counts_by_app(&sample());
        assert_eq!((c["mail"], c["chat"]), (3, 1));
        assert_eq!(badge_text(5), "5");
        assert_eq!(badge_text(120), "99+");
        assert!(badge_matches(
            "Microsoft.WindowsStore_8wekyb3d8bbwe!App",
            "microsoft.windowsstore_8wekyb3d8bbwe!app"
        ));
        assert!(!badge_matches("a!b", "c!d"));
        assert!(!badge_matches("", "x"));
    }

    #[test]
    fn a_collapsed_stack_shows_the_newest_and_a_show_more_row() {
        let m = NcModel {
            access: Access::Allowed,
            notifications: sample(),
            ..NcModel::default()
        };
        let (els, end) = layout_notifications(&m, 400, 0.0);
        let cards = els
            .iter()
            .filter(|e| matches!(e.shape, NcShape::Card { .. }))
            .count();
        assert_eq!(cards, 2, "one per app when collapsed");
        assert!(els
            .iter()
            .any(|e| matches!(&e.shape, NcShape::More { text } if text == "Show 2 more")));
        let mut open = m.clone();
        open.expanded = vec!["mail".into()];
        let (els2, end2) = layout_notifications(&open, 400, 0.0);
        assert_eq!(
            els2.iter()
                .filter(|e| matches!(e.shape, NcShape::Card { .. }))
                .count(),
            4
        );
        assert!(end2 > end);
        assert!(els2
            .iter()
            .any(|e| matches!(&e.shape, NcShape::More { text } if text == "Show less")));
    }

    #[test]
    fn clicks_dismiss_clear_open_and_toggle() {
        let m = NcModel {
            access: Access::Allowed,
            notifications: sample(),
            ..NcModel::default()
        };
        let (els, _) = layout_notifications(&m, 400, 0.0);
        let pt = |f: &dyn Fn(&NcElement) -> bool| {
            let b = els.iter().find(|e| f(e)).unwrap().bounds;
            (b.x + 3.0, b.y + 3.0)
        };
        let (x, y) = pt(&|e| e.action == Some(NcAction::ClearAll));
        assert_eq!(nc_hit(&els, x, y), Some(NcAction::ClearAll));
        let (x, y) = pt(&|e| matches!(e.shape, NcShape::CardDismiss));
        assert!(matches!(nc_hit(&els, x, y), Some(NcAction::Dismiss(_))));
        let (x, y) = pt(&|e| matches!(e.shape, NcShape::GroupClear));
        assert!(matches!(nc_hit(&els, x, y), Some(NcAction::ClearApp(_))));
        let (x, y) = pt(&|e| matches!(e.shape, NcShape::Card { .. }));
        assert!(matches!(
            nc_hit(&els, x + 60.0, y + 40.0),
            Some(NcAction::OpenSource(_))
        ));
        let (x, y) = pt(&|e| matches!(e.shape, NcShape::FocusToggle { .. }));
        assert_eq!(nc_hit(&els, x, y), Some(NcAction::ToggleFocus));
    }

    #[test]
    fn every_access_state_has_a_sensible_panel() {
        let at = |a| {
            layout_notifications(
                &NcModel {
                    access: a,
                    ..NcModel::default()
                },
                0,
                0.0,
            )
            .0
        };
        assert!(at(Access::Unspecified)
            .iter()
            .any(|e| e.action == Some(NcAction::RequestAccess)));
        assert!(at(Access::Denied)
            .iter()
            .any(|e| matches!(e.action, Some(NcAction::OpenSettings(_)))));
        assert!(at(Access::Unavailable)
            .iter()
            .any(|e| matches!(&e.shape, NcShape::Message { .. })));
        let empty = at(Access::Allowed);
        assert!(empty
            .iter()
            .any(|e| matches!(&e.shape, NcShape::Message { text } if text == "No Notifications")));
        assert!(
            !empty.iter().any(|e| e.shape == NcShape::ClearAllButton),
            "nothing to clear"
        );
    }

    #[test]
    fn nothing_overlaps_vertically_between_groups() {
        let m = NcModel {
            access: Access::Allowed,
            notifications: sample(),
            expanded: vec!["mail".into()],
            ..NcModel::default()
        };
        let (els, end) = layout_notifications(&m, 400, 0.0);
        for e in &els {
            assert!(
                e.bounds.bottom() <= end + 0.01
                    && e.bounds.x >= 0.0
                    && e.bounds.x + e.bounds.w <= NC_WIDTH
            );
        }
    }
}
