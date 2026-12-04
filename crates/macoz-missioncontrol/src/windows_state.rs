//! What the switcher and Mission Control know about open windows: the list, pictures kept from
//! the last time each window was visible, program icons, and the order they were used in.

use std::collections::HashMap;

use macoz_core::mission::{Entry, Recent};
use macoz_core::window::WindowId;
use macoz_winapi::{capture, desktops, window_list, wm};
use tiny_skia::Pixmap;

use crate::gfx;

#[derive(Default)]
pub struct State {
    pub recent: Recent,
    /// Last good picture of each window. A window on another desktop cannot be captured, so
    /// this is what Mission Control shows for it.
    pub pictures: HashMap<WindowId, Pixmap>,
    pub icons: HashMap<String, Option<Pixmap>>,
    pub blocklist: Vec<String>,
}

impl State {
    /// Windows a person would call open, newest-used first. `all_desktops` includes other
    /// desktops' windows. Macoz's own surfaces and blocklisted programs are left out.
    pub fn entries(&mut self, all_desktops: bool) -> Vec<Entry> {
        let list = if all_desktops {
            window_list::list_all_desktops()
        } else {
            window_list::list()
        };
        let mut out: Vec<Entry> = list
            .into_iter()
            .filter(|w| !w.title.starts_with("Macoz ") && w.title != "Program Manager")
            .map(|w| {
                let program = w.executable.clone().unwrap_or_default();
                let (width, height) = self
                    .pictures
                    .get(&w.id)
                    .map(|p| (p.width() as i32, p.height() as i32))
                    .or_else(|| wm::visible_rect(w.id).map(|r| (r.width(), r.height())))
                    .unwrap_or((0, 0));
                Entry {
                    id: w.id,
                    title: w.title,
                    program,
                    desktop: desktops::window_desktop(w.id).unwrap_or(usize::MAX),
                    width,
                    height,
                }
            })
            .filter(|e| {
                let name = e
                    .program
                    .rsplit(['\\', '/'])
                    .next()
                    .unwrap_or("")
                    .to_ascii_lowercase();
                !self.blocklist.contains(&name) && !name.starts_with("macoz-")
            })
            .collect();
        // Windows on every desktop (pinned) have no desktop: treat them as the current one.
        let current = desktops::current_index();
        for e in &mut out {
            if e.desktop == usize::MAX {
                e.desktop = current;
            }
        }
        self.recent.sort(&mut out);
        out
    }

    /// Refresh pictures of `ids` that can be captured within `budget_ms`; the rest keep their
    /// last picture.
    pub fn capture_many(&mut self, ids: &[WindowId], max_w: u32, max_h: u32, budget_ms: u64) {
        for (id, pic) in capture::windows_within(ids, max_w, max_h, budget_ms) {
            if let Some(pm) = gfx::to_pixmap(&pic) {
                self.pictures.insert(id, pm);
            }
        }
    }

    pub fn icon(&mut self, program: &str) -> Option<&Pixmap> {
        self.icons
            .entry(program.to_string())
            .or_insert_with(|| gfx::icon_for(program))
            .as_ref()
    }

    /// Forget pictures of windows that no longer exist.
    pub fn prune(&mut self, alive: &[Entry]) {
        self.pictures
            .retain(|id, _| alive.iter().any(|e| e.id == *id));
    }
}
