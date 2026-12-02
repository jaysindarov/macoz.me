//! The window registry — `plan.md` Phase 1.
//!
//! Tracks every open top-level window and which one has focus, seeded by enumeration and
//! kept current by shell-hook events rather than polling. It lives in `lumen-core`, not
//! in the dock, because Phases 2, 4 and 5 all need it — and because keeping it away from
//! Win32 means its logic is testable on any machine, through [`WindowSource`].

use std::collections::btree_map::Entry;
use std::collections::BTreeMap;

use tracing::debug;

use crate::window::{ShellEvent, WindowId, WindowInfo};

/// Where window facts come from. `lumen-shell` implements this over Win32; tests
/// implement it over a `Vec`.
pub trait WindowSource {
    /// Every window a user would consider open, ghosts excluded.
    fn list(&self) -> Vec<WindowInfo>;

    /// One window, or `None` if it is gone, hidden, cloaked, or not the kind of window a
    /// user would call open.
    fn info(&self, id: WindowId) -> Option<WindowInfo>;
}

/// What changed, for surfaces that want to react rather than re-read everything.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Change {
    Added(WindowId),
    Removed(WindowId),
    Updated(WindowId),
    FocusChanged(Option<WindowId>),
    /// The event was about a window we do not track (a tooltip, a ghost, a window with
    /// no title yet). Nothing to do.
    Ignored,
}

#[derive(Debug, Default)]
pub struct WindowRegistry {
    windows: BTreeMap<WindowId, WindowInfo>,
    focused: Option<WindowId>,
}

impl WindowRegistry {
    /// Build the initial picture by enumeration. Shell hooks only report changes, so
    /// without this the registry would stay empty until something opened.
    pub fn seed(source: &dyn WindowSource) -> Self {
        let windows: BTreeMap<_, _> = source.list().into_iter().map(|w| (w.id, w)).collect();
        debug!(count = windows.len(), "window registry seeded");
        Self {
            windows,
            focused: None,
        }
    }

    /// Re-enumerate from scratch. Used after Explorer restarts, when our shell-hook
    /// registration was thrown away and we may have missed events.
    pub fn resync(&mut self, source: &dyn WindowSource) {
        let before = self.windows.len();
        self.windows = source.list().into_iter().map(|w| (w.id, w)).collect();
        if let Some(focused) = self.focused {
            if !self.windows.contains_key(&focused) {
                self.focused = None;
            }
        }
        debug!(
            before,
            after = self.windows.len(),
            "window registry resynced"
        );
    }

    pub fn apply(&mut self, source: &dyn WindowSource, event: ShellEvent) -> Change {
        match event {
            ShellEvent::Created(id) => match source.info(id) {
                Some(info) => {
                    self.windows.insert(id, info);
                    Change::Added(id)
                }
                // Windows reports creation before the window has a title; it will show
                // up on the next redraw or activation event.
                None => Change::Ignored,
            },
            ShellEvent::Destroyed(id) => {
                if self.windows.remove(&id).is_some() {
                    if self.focused == Some(id) {
                        self.focused = None;
                    }
                    Change::Removed(id)
                } else {
                    Change::Ignored
                }
            }
            ShellEvent::Activated(id) => {
                // Activation is also our second chance at a window we skipped above.
                if let Some(id) = id {
                    if let Entry::Vacant(slot) = self.windows.entry(id) {
                        if let Some(info) = source.info(id) {
                            slot.insert(info);
                        }
                    }
                }
                // Closed UWP apps hide or cloak their frame window instead of destroying it,
                // so no Destroyed event ever comes. Focus moves when anything closes: drop
                // whatever no longer counts as open.
                if let Some(gone) = self.prune(source) {
                    self.focused = id;
                    return Change::Removed(gone);
                }
                if self.focused == id {
                    Change::Ignored
                } else {
                    self.focused = id;
                    Change::FocusChanged(id)
                }
            }
            ShellEvent::Redraw(id) => match source.info(id) {
                Some(info) => {
                    let changed = self.windows.get(&id) != Some(&info);
                    self.windows.insert(id, info);
                    if changed {
                        Change::Updated(id)
                    } else {
                        Change::Ignored
                    }
                }
                // A tracked window that stopped counting as open (hidden, cloaked, untitled).
                None => match self.windows.remove(&id) {
                    Some(_) => {
                        if self.focused == Some(id) {
                            self.focused = None;
                        }
                        Change::Removed(id)
                    }
                    None => Change::Ignored,
                },
            },
            ShellEvent::Other(_) => Change::Ignored,
        }
    }

    /// Forget windows the source no longer reports as open; returns one of them, if any.
    fn prune(&mut self, source: &dyn WindowSource) -> Option<WindowId> {
        let gone: Vec<WindowId> = self
            .windows
            .keys()
            .copied()
            .filter(|id| source.info(*id).is_none())
            .collect();
        for id in &gone {
            self.windows.remove(id);
            if self.focused == Some(*id) {
                self.focused = None;
            }
        }
        if !gone.is_empty() {
            debug!(
                count = gone.len(),
                "dropped windows that are no longer open"
            );
        }
        gone.first().copied()
    }

    pub fn windows(&self) -> impl Iterator<Item = &WindowInfo> {
        self.windows.values()
    }

    pub fn get(&self, id: WindowId) -> Option<&WindowInfo> {
        self.windows.get(&id)
    }

    pub fn focused(&self) -> Option<&WindowInfo> {
        self.focused.and_then(|id| self.windows.get(&id))
    }

    pub fn len(&self) -> usize {
        self.windows.len()
    }

    pub fn is_empty(&self) -> bool {
        self.windows.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use std::cell::RefCell;

    use super::*;

    /// A window source we can drive: what it reports is whatever the test put in it.
    #[derive(Default)]
    struct FakeWindows {
        visible: RefCell<Vec<WindowInfo>>,
    }

    impl FakeWindows {
        fn with(windows: &[WindowInfo]) -> Self {
            Self {
                visible: RefCell::new(windows.to_vec()),
            }
        }

        fn add(&self, window: WindowInfo) {
            self.visible.borrow_mut().push(window);
        }

        fn remove(&self, id: WindowId) {
            self.visible.borrow_mut().retain(|w| w.id != id);
        }

        fn retitle(&self, id: WindowId, title: &str) {
            for window in self.visible.borrow_mut().iter_mut() {
                if window.id == id {
                    window.title = title.to_string();
                }
            }
        }
    }

    impl WindowSource for FakeWindows {
        fn list(&self) -> Vec<WindowInfo> {
            self.visible.borrow().clone()
        }

        fn info(&self, id: WindowId) -> Option<WindowInfo> {
            self.visible.borrow().iter().find(|w| w.id == id).cloned()
        }
    }

    fn window(id: isize, title: &str) -> WindowInfo {
        WindowInfo {
            id: WindowId(id),
            title: title.into(),
            pid: id as u32,
            executable: Some(format!(r"C:\apps\app{id}.exe")),
            minimized: false,
        }
    }

    #[test]
    fn a_window_hidden_without_being_destroyed_goes_on_the_next_focus_change() {
        // Closing Settings on Windows 11 hides its frame window; no Destroyed event.
        let source = FakeWindows::with(&[window(1, "Settings"), window(2, "Notepad")]);
        let mut registry = WindowRegistry::seed(&source);
        source.remove(WindowId(1));
        assert_eq!(
            registry.apply(&source, ShellEvent::Activated(Some(WindowId(2)))),
            Change::Removed(WindowId(1))
        );
        assert_eq!(registry.len(), 1);
        assert_eq!(registry.focused().map(|w| w.id), Some(WindowId(2)));
    }

    #[test]
    fn a_redraw_of_a_window_that_stopped_counting_removes_it() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        source.remove(WindowId(1));
        assert_eq!(
            registry.apply(&source, ShellEvent::Redraw(WindowId(1))),
            Change::Removed(WindowId(1))
        );
        assert_eq!(
            registry.apply(&source, ShellEvent::Redraw(WindowId(1))),
            Change::Ignored
        );
    }

    #[test]
    fn seeds_from_enumeration() {
        let source = FakeWindows::with(&[window(1, "One"), window(2, "Two")]);
        let registry = WindowRegistry::seed(&source);
        assert_eq!(registry.len(), 2);
        assert!(registry.focused().is_none());
    }

    #[test]
    fn tracks_creation_and_destruction() {
        let source = FakeWindows::default();
        let mut registry = WindowRegistry::seed(&source);

        source.add(window(1, "One"));
        assert_eq!(
            registry.apply(&source, ShellEvent::Created(WindowId(1))),
            Change::Added(WindowId(1))
        );
        assert_eq!(registry.len(), 1);

        source.remove(WindowId(1));
        assert_eq!(
            registry.apply(&source, ShellEvent::Destroyed(WindowId(1))),
            Change::Removed(WindowId(1))
        );
        assert!(registry.is_empty());
    }

    #[test]
    fn a_window_created_before_it_has_a_title_is_picked_up_on_activation() {
        // This is the real Windows behaviour: HSHELL_WINDOWCREATED arrives while the
        // window still has no title, so it fails the "is this a user window" filter.
        let source = FakeWindows::default();
        let mut registry = WindowRegistry::seed(&source);

        assert_eq!(
            registry.apply(&source, ShellEvent::Created(WindowId(7))),
            Change::Ignored
        );
        assert!(registry.is_empty());

        // A moment later it has a title and gets focus.
        source.add(window(7, "Now I exist"));
        assert_eq!(
            registry.apply(&source, ShellEvent::Activated(Some(WindowId(7)))),
            Change::FocusChanged(Some(WindowId(7)))
        );
        assert_eq!(registry.len(), 1);
        assert_eq!(
            registry.focused().map(|w| w.title.as_str()),
            Some("Now I exist")
        );
    }

    #[test]
    fn destroying_the_focused_window_clears_focus() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        registry.apply(&source, ShellEvent::Activated(Some(WindowId(1))));
        assert!(registry.focused().is_some());

        source.remove(WindowId(1));
        registry.apply(&source, ShellEvent::Destroyed(WindowId(1)));
        assert!(registry.focused().is_none());
    }

    #[test]
    fn repeated_activation_of_the_same_window_is_not_a_change() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        registry.apply(&source, ShellEvent::Activated(Some(WindowId(1))));
        assert_eq!(
            registry.apply(&source, ShellEvent::Activated(Some(WindowId(1)))),
            Change::Ignored
        );
    }

    #[test]
    fn a_redraw_that_changes_nothing_is_ignored() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        assert_eq!(
            registry.apply(&source, ShellEvent::Redraw(WindowId(1))),
            Change::Ignored
        );
    }

    #[test]
    fn a_redraw_that_renames_a_window_is_an_update() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        source.retitle(WindowId(1), "One — edited");
        assert_eq!(
            registry.apply(&source, ShellEvent::Redraw(WindowId(1))),
            Change::Updated(WindowId(1))
        );
        assert_eq!(registry.get(WindowId(1)).unwrap().title, "One — edited");
    }

    #[test]
    fn destroying_an_untracked_window_is_ignored() {
        let source = FakeWindows::default();
        let mut registry = WindowRegistry::seed(&source);
        assert_eq!(
            registry.apply(&source, ShellEvent::Destroyed(WindowId(99))),
            Change::Ignored
        );
    }

    #[test]
    fn focusing_the_desktop_clears_focus_without_losing_windows() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        registry.apply(&source, ShellEvent::Activated(Some(WindowId(1))));

        assert_eq!(
            registry.apply(&source, ShellEvent::Activated(None)),
            Change::FocusChanged(None)
        );
        assert!(registry.focused().is_none());
        assert_eq!(registry.len(), 1);
    }

    #[test]
    fn resync_after_an_explorer_restart_drops_focus_on_a_vanished_window() {
        let source = FakeWindows::with(&[window(1, "One"), window(2, "Two")]);
        let mut registry = WindowRegistry::seed(&source);
        registry.apply(&source, ShellEvent::Activated(Some(WindowId(2))));

        // Explorer restarted and, while we were deaf to events, window 2 closed.
        source.remove(WindowId(2));
        registry.resync(&source);

        assert_eq!(registry.len(), 1);
        assert!(registry.focused().is_none());
    }

    #[test]
    fn resync_keeps_focus_when_the_window_survived() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        registry.apply(&source, ShellEvent::Activated(Some(WindowId(1))));
        registry.resync(&source);
        assert_eq!(registry.focused().map(|w| w.id), Some(WindowId(1)));
    }

    #[test]
    fn unknown_shell_events_change_nothing() {
        let source = FakeWindows::with(&[window(1, "One")]);
        let mut registry = WindowRegistry::seed(&source);
        assert_eq!(
            registry.apply(&source, ShellEvent::Other(42)),
            Change::Ignored
        );
        assert_eq!(registry.len(), 1);
    }
}
