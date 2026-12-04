//! The settings app's page model. What is on screen: the blocks of a page, their heights, the actions they trigger, and the
//! keyboard focus order. Pure, so it can be tested without a window.

use crate::settings_model::{fields_of, Field, Page};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// A sidebar entry.
    Go(Page),
    /// The control of the field at this index in `FIELDS`.
    Field(usize),
    ResetPage,
    Restore,
    /// Turn Full Shell Mode on or off (the watchdog program shows its own warning).
    FullShell,
    Close,
    Next,
    Back,
    Finish,
    OpenNotifications,
}

/// One thing in the content column.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Block {
    Title(&'static str),
    Body(&'static str),
    Field(usize),
    Button(Action, &'static str),
    Space(f32),
}

/// Logical heights.
pub const TITLE_H: f32 = 56.0;
pub const FIELD_H: f32 = 56.0;
pub const BUTTON_H: f32 = 56.0;

impl Block {
    /// Height in logical pixels; `body_lines` is how many lines a [`Block::Body`] wraps to.
    pub fn height(&self, body_lines: usize) -> f32 {
        match self {
            Block::Title(_) => TITLE_H,
            Block::Body(_) => 12.0 + 20.0 * body_lines as f32,
            Block::Field(_) => FIELD_H,
            Block::Button(..) => BUTTON_H,
            Block::Space(h) => *h,
        }
    }

    /// Can the keyboard land on it?
    pub fn focusable(&self) -> bool {
        matches!(self, Block::Field(_) | Block::Button(..))
    }
}

pub fn field_index(path: &str) -> usize {
    crate::settings_model::FIELDS
        .iter()
        .position(|f| f.path == path)
        .unwrap_or(0)
}

/// The content of a settings page.
pub fn page_blocks(page: Page) -> Vec<Block> {
    use crate::settings_model::FIELDS;
    let mut v = vec![Block::Title(page.label())];
    if page == Page::Restore {
        v.push(Block::Body("restore.body"));
        v.push(Block::Space(10.0));
        v.push(Block::Button(Action::Restore, "restore.button"));
        v.push(Block::Space(24.0));
        v.push(Block::Body("fullshell.body"));
        v.push(Block::Space(10.0));
        v.push(Block::Button(Action::FullShell, "fullshell.button"));
        return v;
    }
    for fld in fields_of(page) {
        let i = FIELDS
            .iter()
            .position(|f| std::ptr::eq(f, fld))
            .unwrap_or(0);
        v.push(Block::Field(i));
    }
    v.push(Block::Space(8.0));
    v.push(Block::Button(Action::ResetPage, "ui.reset_page"));
    v
}

/// The first-run walkthrough, one step at a time.
pub const ONBOARDING_STEPS: usize = 5;

pub fn onboarding_blocks(step: usize) -> Vec<Block> {
    let mut v = Vec::new();
    match step {
        0 => {
            v.push(Block::Title("onb.welcome"));
            v.push(Block::Body("onb.welcome_body"));
            v.push(Block::Field(field_index("general.language")));
        }
        1 => {
            v.push(Block::Title("onb.look"));
            v.push(Block::Field(field_index("general.appearance")));
            v.push(Block::Field(field_index("general.apply_to_windows")));
        }
        2 => {
            v.push(Block::Title("onb.dock"));
            v.push(Block::Body("onb.dock_body"));
            v.push(Block::Field(field_index("dock.autohide")));
        }
        3 => {
            v.push(Block::Title("onb.notifications"));
            v.push(Block::Body("onb.notifications_body"));
            v.push(Block::Button(
                Action::OpenNotifications,
                "onb.open_notifications",
            ));
        }
        _ => {
            v.push(Block::Title("onb.safety"));
            v.push(Block::Body("onb.safety_body"));
        }
    }
    v
}

/// Indices of the blocks the keyboard can reach, in order.
pub fn focus_order(blocks: &[Block]) -> Vec<usize> {
    blocks
        .iter()
        .enumerate()
        .filter(|(_, b)| b.focusable())
        .map(|(i, _)| i)
        .collect()
}

/// Move focus one step (wrapping). `current` is an index into `order`.
pub fn move_focus(current: usize, len: usize, backwards: bool) -> usize {
    if len == 0 {
        return 0;
    }
    if backwards {
        (current + len - 1) % len
    } else {
        (current + 1) % len
    }
}

/// Next value of a choice: `options` are the field's, `current` the stored value.
pub fn next_choice<'a>(
    options: &'a [(&'a str, &'a str)],
    current: &str,
    backwards: bool,
) -> Option<&'a str> {
    if options.is_empty() {
        return None;
    }
    let at = options.iter().position(|(v, _)| *v == current).unwrap_or(0);
    let next = if backwards {
        (at + options.len() - 1) % options.len()
    } else {
        (at + 1) % options.len()
    };
    Some(options[next].0)
}

/// A number stepped by `step` and kept inside `min..=max`.
pub fn step_number(value: i64, step: i64, min: i64, max: i64, up: bool) -> i64 {
    (if up { value + step } else { value - step }).clamp(min, max)
}

/// Break `text` into lines no wider than `max` using `measure` for widths.
pub fn wrap(text: &str, max: f32, mut measure: impl FnMut(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    let mut line = String::new();
    for word in text.split_whitespace() {
        let candidate = if line.is_empty() {
            word.to_string()
        } else {
            format!("{line} {word}")
        };
        if line.is_empty() || measure(&candidate) <= max {
            line = candidate;
        } else {
            lines.push(std::mem::take(&mut line));
            line = word.to_string();
        }
    }
    if !line.is_empty() {
        lines.push(line);
    }
    lines
}

pub fn field(i: usize) -> &'static Field {
    &crate::settings_model::FIELDS[i]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_page_has_a_title_and_reachable_controls() {
        for page in Page::ALL {
            let blocks = page_blocks(page);
            assert!(matches!(blocks[0], Block::Title(_)));
            assert!(
                !focus_order(&blocks).is_empty(),
                "{page:?} has nothing the keyboard can reach"
            );
        }
    }

    #[test]
    fn page_fields_are_the_right_ones_not_the_first() {
        let blocks = page_blocks(Page::General);
        let paths: Vec<_> = blocks
            .iter()
            .filter_map(|b| {
                if let Block::Field(i) = b {
                    Some(field(*i).path)
                } else {
                    None
                }
            })
            .collect();
        assert_eq!(
            paths,
            vec![
                "general.start_at_login",
                "general.language",
                "general.animations"
            ]
        );
    }

    #[test]
    fn restore_page_has_the_visible_button() {
        let blocks = page_blocks(Page::Restore);
        assert!(blocks
            .iter()
            .any(|b| matches!(b, Block::Button(Action::Restore, _))));
    }

    #[test]
    fn onboarding_covers_the_planned_topics() {
        let all: Vec<_> = (0..ONBOARDING_STEPS).flat_map(onboarding_blocks).collect();
        let has = |k: &str| all.iter().any(|b| matches!(b, Block::Title(t) if *t == k));
        for k in ["onb.look", "onb.dock", "onb.notifications", "onb.safety"] {
            assert!(has(k), "{k}");
        }
        // Dark/light and dock position choices are real settings.
        assert!(all
            .iter()
            .any(|b| matches!(b, Block::Field(i) if field(*i).path == "general.appearance")));
        assert!(all
            .iter()
            .any(|b| matches!(b, Block::Field(i) if field(*i).path == "dock.autohide")));
    }

    #[test]
    fn focus_wraps_both_ways() {
        assert_eq!(move_focus(2, 3, false), 0);
        assert_eq!(move_focus(0, 3, true), 2);
        assert_eq!(move_focus(0, 0, false), 0);
    }

    #[test]
    fn choices_and_numbers_step_sensibly() {
        let opts = [("a", "x"), ("b", "y"), ("c", "z")];
        assert_eq!(next_choice(&opts, "a", false), Some("b"));
        assert_eq!(next_choice(&opts, "a", true), Some("c"));
        assert_eq!(next_choice(&opts, "nope", false), Some("b"));
        assert_eq!(step_number(64, 4, 32, 128, true), 68);
        assert_eq!(step_number(32, 4, 32, 128, false), 32);
        assert_eq!(step_number(126, 4, 32, 128, true), 128);
    }

    #[test]
    fn wrap_breaks_on_width() {
        let lines = wrap("one two three four", 9.0, |s| s.chars().count() as f32);
        assert_eq!(lines, vec!["one two", "three", "four"]);
        assert!(wrap("", 10.0, |_| 0.0).is_empty());
        assert_eq!(
            wrap("verylongword", 3.0, |s| s.len() as f32),
            vec!["verylongword"]
        );
    }
}
