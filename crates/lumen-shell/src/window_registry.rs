//! The window registry — `plan.md` Phase 1.
//!
//! Tracks every open top-level window and which one has focus, seeded by enumeration and
//! kept current by shell-hook events rather than polling. It lives in `lumen-shell`, not
//! in the dock, because Phases 2, 4 and 5 all need it (`plan.md`, dependencies).

use std::collections::BTreeMap;

use lumen_winapi::window_list::{self, ShellEvent, WindowId, WindowInfo};
use tracing::debug;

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
    pub fn seed() -> Self {
        let windows: BTreeMap<_, _> = window_list::list().into_iter().map(|w| (w.id, w)).collect();
        debug!(count = windows.len(), "window registry seeded");
        Self {
            windows,
            focused: None,
        }
    }

    /// Re-enumerate from scratch. Used after Explorer restarts, when our shell-hook
    /// registration was thrown away and we may have missed events.
    pub fn resync(&mut self) {
        let before = self.windows.len();
        self.windows = window_list::list().into_iter().map(|w| (w.id, w)).collect();
        if !self
            .windows
            .contains_key(&self.focused.unwrap_or(WindowId(0)))
        {
            self.focused = None;
        }
        debug!(
            before,
            after = self.windows.len(),
            "window registry resynced"
        );
    }

    pub fn apply(&mut self, event: ShellEvent) -> Change {
        match event {
            ShellEvent::Created(id) => match window_list::info(id) {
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
                    if let std::collections::btree_map::Entry::Vacant(slot) = self.windows.entry(id)
                    {
                        if let Some(info) = window_list::info(id) {
                            slot.insert(info);
                        }
                    }
                }
                if self.focused == id {
                    Change::Ignored
                } else {
                    self.focused = id;
                    Change::FocusChanged(id)
                }
            }
            ShellEvent::Redraw(id) => match window_list::info(id) {
                Some(info) => {
                    let changed = self.windows.get(&id) != Some(&info);
                    self.windows.insert(id, info);
                    if changed {
                        Change::Updated(id)
                    } else {
                        Change::Ignored
                    }
                }
                None => Change::Ignored,
            },
            ShellEvent::Other(_) => Change::Ignored,
        }
    }

    pub fn windows(&self) -> impl Iterator<Item = &WindowInfo> {
        self.windows.values()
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
