//! Launchpad's state and behaviour: tabs, paging, search-to-filter, folders, drag to reorder,
//! right-click menu, uninstall confirmation. Painting is in `pad_view`. Everything is in logical
//! pixels; the caller divides pointer positions by the display scale.

use std::time::{Duration, Instant};

use macoz_core::launchpad::{cells, Arrangement, Category, Cell, Entry, InstalledApp, Tab};
use macoz_core::panels::Box2;

pub const VK_LEFT: u32 = 0x25;
pub const VK_UP: u32 = 0x26;
pub const VK_RIGHT: u32 = 0x27;
pub const VK_DOWN: u32 = 0x28;
pub const VK_PRIOR: u32 = 0x21;
pub const VK_NEXT: u32 = 0x22;
const VK_RETURN: u32 = 0x0D;
const VK_ESCAPE: u32 = 0x1B;
const VK_BACK: u32 = 0x08;
const VK_TAB: u32 = 0x09;

/// A drag counts once the pointer has moved this far.
const DRAG_SLOP: f32 = 6.0;
/// A dragged icon held this close to the top or bottom of the grid scrolls it.
const EDGE: f32 = 56.0;
/// How far one notch of the mouse wheel scrolls the grid, logical pixels.
const WHEEL_STEP: f32 = 110.0;

/// Grid geometry for a screen of `w` x `h` logical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Geo {
    pub w: f32,
    pub h: f32,
    pub cols: usize,
    pub cell_w: f32,
    pub cell_h: f32,
    pub x0: f32,
    pub y0: f32,
}

impl Geo {
    pub fn new(w: f32, h: f32) -> Self {
        let cols = (((w - 120.0) / 170.0) as usize).clamp(3, 8);
        let cell_w = ((w - 120.0) / cols as f32).min(190.0);
        let cell_h = 150.0;
        let gw = cell_w * cols as f32;
        Self {
            w,
            h,
            cols,
            cell_w,
            cell_h,
            x0: (w - gw) / 2.0,
            y0: 150.0,
        }
    }

    /// Bottom of the area the grid scrolls in (the top is `y0`).
    pub fn view_bottom(&self) -> f32 {
        self.h - 36.0
    }

    /// How far the grid of `n` cells can scroll.
    pub fn max_scroll(&self, n: usize) -> f32 {
        let rows = n.div_ceil(self.cols) as f32;
        (rows * self.cell_h - (self.view_bottom() - self.y0) + 24.0).max(0.0)
    }

    /// The box of the `i`th cell of the grid, scrolled up by `scroll`. The grid is one long
    /// column of rows that scrolls downwards, as in the latest macOS, not pages side by side.
    pub fn cell(&self, i: usize, scroll: f32) -> Box2 {
        let (c, r) = (i % self.cols, i / self.cols);
        Box2::new(
            self.x0 + c as f32 * self.cell_w,
            self.y0 + r as f32 * self.cell_h - scroll,
            self.cell_w,
            self.cell_h,
        )
    }

    /// Which cell is at (x, y) with the grid scrolled by `scroll`, and whether the point is in
    /// the middle of it (a drop there makes a folder) rather than at its edges (a drop there
    /// reorders). Points outside the scrolling area hit nothing.
    pub fn slot_at(&self, x: f32, y: f32, scroll: f32) -> Option<(usize, bool)> {
        if y < self.y0 || y > self.view_bottom() {
            return None;
        }
        let gx = x - self.x0;
        let gy = y - self.y0 + scroll;
        if gx < 0.0 || gy < 0.0 {
            return None;
        }
        let (c, r) = ((gx / self.cell_w) as usize, (gy / self.cell_h) as usize);
        if c >= self.cols {
            return None;
        }
        let i = r * self.cols + c;
        let b = self.cell(i, scroll);
        let centre = (x - (b.x + b.w / 2.0)).abs() < b.w * 0.25 && (y - (b.y + 50.0)).abs() < 40.0;
        Some((i, centre))
    }
}

/// The open folder's panel, in logical pixels.
pub fn folder_panel(geo: &Geo, n: usize) -> Box2 {
    let cols = 4usize;
    let rows = n.div_ceil(cols).max(1);
    let w = cols as f32 * 150.0 + 60.0;
    let h = rows as f32 * 130.0 + 110.0;
    Box2::new((geo.w - w) / 2.0, (geo.h - h) / 2.0, w, h)
}

/// The box of the `i`th app inside the folder panel.
pub fn folder_cell(panel: Box2, i: usize) -> Box2 {
    let (c, r) = (i % 4, i / 4);
    Box2::new(
        panel.x + 30.0 + c as f32 * 150.0,
        panel.y + 80.0 + r as f32 * 130.0,
        150.0,
        130.0,
    )
}

#[derive(Clone, Debug)]
pub struct Menu {
    pub x: f32,
    pub y: f32,
    pub aumid: String,
}

pub const MENU_W: f32 = 190.0;
pub const MENU_ROW: f32 = 34.0;
pub const MENU_ITEMS: [&str; 2] = ["Open", "Uninstall\u{2026}"];

#[derive(Clone, Debug)]
pub enum DragSrc {
    /// A cell of the grid (index into `Pad::cells`).
    Cell(usize),
    /// An app inside the open folder.
    FolderApp { aumid: String },
}

#[derive(Clone, Debug)]
pub struct Drag {
    pub src: DragSrc,
    pub aumid: String,
    pub start: (f32, f32),
    pub at: (f32, f32),
    pub active: bool,
}

/// What the caller must do after an event.
#[derive(Default, Debug)]
pub struct Out {
    pub redraw: bool,
    pub launch: Option<String>,
    pub close: bool,
    pub save: bool,
    pub uninstall: Option<InstalledApp>,
}

impl Out {
    fn redraw() -> Self {
        Self {
            redraw: true,
            ..Self::default()
        }
    }
}

pub struct Hits {
    pub tabs: Vec<(Box2, Tab)>,
    pub folder_title: Option<Box2>,
    /// The two buttons of the confirmation box: cancel, uninstall.
    pub confirm: Option<(Box2, Box2)>,
}

pub struct Pad {
    pub apps: Vec<InstalledApp>,
    pub arr: Arrangement,
    pub tab: Tab,
    pub query: String,
    /// How far the grid is scrolled down, logical pixels.
    pub scroll: f32,
    pub cells: Vec<Cell>,
    /// Keyboard highlight: index into `cells`.
    pub sel: Option<usize>,
    pub folder: Option<usize>,
    pub renaming: Option<String>,
    /// The name has not been touched yet: the first key replaces it, as when a field is selected.
    rename_fresh: bool,
    pub drag: Option<Drag>,
    pub menu: Option<Menu>,
    pub confirm: Option<InstalledApp>,
    pub toast: Option<(String, Instant)>,
    pub geo: Geo,
    pub hits: Hits,
}

impl Pad {
    pub fn new(apps: Vec<InstalledApp>, mut arr: Arrangement, w: f32, h: f32) -> Self {
        arr.reconcile(&apps);
        let mut pad = Self {
            apps,
            arr,
            tab: Tab::All,
            query: String::new(),
            scroll: 0.0,
            cells: Vec::new(),
            sel: None,
            folder: None,
            renaming: None,
            rename_fresh: false,
            drag: None,
            menu: None,
            confirm: None,
            toast: None,
            geo: Geo::new(w, h),
            hits: Hits {
                tabs: Vec::new(),
                folder_title: None,
                confirm: None,
            },
        };
        pad.rebuild();
        pad
    }

    pub fn set_apps(&mut self, apps: Vec<InstalledApp>) {
        self.apps = apps;
        self.arr.reconcile(&self.apps);
        self.rebuild();
    }

    pub fn max_scroll(&self) -> f32 {
        self.geo.max_scroll(self.cells.len())
    }

    /// Scroll by `dy` logical pixels (positive: further down the list). Returns whether it moved.
    pub fn scroll_by(&mut self, dy: f32) -> bool {
        let next = (self.scroll + dy).clamp(0.0, self.max_scroll());
        let moved = (next - self.scroll).abs() > 0.1;
        self.scroll = next;
        moved
    }

    /// A mouse-wheel turn of `delta` (120 per notch, positive away from the user: up the list).
    pub fn wheel(&mut self, delta: i32) -> Out {
        if self.folder.is_some() {
            return Out::default();
        }
        if self.scroll_by(-(delta as f32) / 120.0 * WHEEL_STEP) {
            Out::redraw()
        } else {
            Out::default()
        }
    }

    /// Scroll just enough to show cell `i`.
    fn reveal(&mut self, i: usize) {
        let b = self.geo.cell(i, self.scroll);
        if b.y < self.geo.y0 {
            self.scroll_by(b.y - self.geo.y0);
        } else if b.y + b.h > self.geo.view_bottom() {
            self.scroll_by(b.y + b.h - self.geo.view_bottom());
        }
    }

    pub fn rebuild(&mut self) {
        self.cells = cells(&self.arr, &self.apps, self.tab, &self.query);
        self.scroll = self.scroll.clamp(0.0, self.max_scroll());
        if let Some(s) = self.sel {
            if s >= self.cells.len() {
                self.sel = self.cells.len().checked_sub(1);
            }
        }
        if self
            .folder
            .is_some_and(|f| !matches!(self.arr.items.get(f), Some(Entry::Folder { .. })))
        {
            self.folder = None;
        }
    }

    /// The cells at least partly in view, with their index.
    pub fn visible_cells(&self) -> impl Iterator<Item = (usize, &Cell)> {
        let cols = self.geo.cols;
        let first_row = (self.scroll / self.geo.cell_h).floor() as usize;
        let rows = ((self.geo.view_bottom() - self.geo.y0) / self.geo.cell_h).ceil() as usize + 1;
        self.cells
            .iter()
            .enumerate()
            .skip(first_row * cols)
            .take(rows * cols)
    }

    pub fn app(&self, aumid: &str) -> Option<&InstalledApp> {
        self.apps.iter().find(|a| a.aumid == aumid)
    }

    /// Apps whose icons the current view needs.
    pub fn visible_aumids(&self) -> Vec<String> {
        let mut v = Vec::new();
        for (_, c) in self.visible_cells() {
            match c {
                Cell::App(a) => v.push(a.clone()),
                Cell::Folder { apps, .. } => v.extend(apps.iter().take(9).cloned()),
            }
        }
        if let Some(Entry::Folder { apps, .. }) = self.folder.and_then(|f| self.arr.items.get(f)) {
            v.extend(apps.iter().cloned());
        }
        v
    }

    fn reorderable(&self) -> bool {
        self.tab == Tab::All && self.query.trim().is_empty()
    }

    pub fn folder_apps(&self) -> Vec<String> {
        match self.folder.and_then(|f| self.arr.items.get(f)) {
            Some(Entry::Folder { apps, .. }) => apps.clone(),
            _ => Vec::new(),
        }
    }

    pub fn tick(&mut self) -> Out {
        let mut out = Out::default();
        if self
            .toast
            .as_ref()
            .is_some_and(|(_, t)| t.elapsed() > Duration::from_secs(4))
        {
            self.toast = None;
            out.redraw = true;
        }
        // A dragged icon held near the top or bottom of the grid scrolls it.
        let edge = self.drag.as_ref().filter(|d| d.active).map(|d| {
            if d.at.1 < self.geo.y0 + EDGE {
                -1.0
            } else if d.at.1 > self.geo.view_bottom() - EDGE {
                1.0
            } else {
                0.0
            }
        });
        if let Some(side) = edge {
            if side != 0.0 && self.scroll_by(side * self.geo.cell_h * 0.35) {
                out.redraw = true;
            }
        }
        out
    }

    // -----------------------------------------------------------------------------------------
    // Keyboard
    // -----------------------------------------------------------------------------------------

    pub fn char(&mut self, c: char) -> Out {
        if let Some(name) = &mut self.renaming {
            if std::mem::take(&mut self.rename_fresh) {
                name.clear();
            }
            if name.chars().count() < 40 {
                name.push(c);
            }
            return Out::redraw();
        }
        if self.confirm.is_some() || self.menu.is_some() || self.folder.is_some() {
            return Out::default();
        }
        if self.query.chars().count() < 60 {
            self.query.push(c);
            self.scroll = 0.0;
            self.sel = Some(0);
            self.rebuild();
        }
        Out::redraw()
    }

    pub fn key(&mut self, vk: u32, shift: bool) -> Out {
        // Modal pieces first.
        if let Some(app) = self.confirm.clone() {
            return match vk {
                VK_RETURN => {
                    self.confirm = None;
                    Out {
                        redraw: true,
                        uninstall: Some(app),
                        ..Out::default()
                    }
                }
                VK_ESCAPE => {
                    self.confirm = None;
                    Out::redraw()
                }
                _ => Out::default(),
            };
        }
        if self.menu.is_some() {
            if vk == VK_ESCAPE {
                self.menu = None;
                return Out::redraw();
            }
            return Out::default();
        }
        if let Some(name) = &mut self.renaming {
            match vk {
                VK_BACK => {
                    if std::mem::take(&mut self.rename_fresh) {
                        name.clear();
                    } else {
                        name.pop();
                    }
                }
                VK_RETURN => {
                    let n = std::mem::take(name);
                    self.renaming = None;
                    if let Some(f) = self.folder {
                        self.arr.rename_folder(f, &n);
                        self.rebuild();
                    }
                    return Out {
                        redraw: true,
                        save: true,
                        ..Out::default()
                    };
                }
                VK_ESCAPE => self.renaming = None,
                _ => {}
            }
            return Out::redraw();
        }
        match vk {
            VK_ESCAPE => {
                if self.folder.is_some() {
                    self.folder = None;
                    Out::redraw()
                } else if !self.query.is_empty() {
                    self.query.clear();
                    self.rebuild();
                    Out::redraw()
                } else {
                    Out {
                        close: true,
                        ..Out::default()
                    }
                }
            }
            VK_BACK => {
                self.query.pop();
                self.scroll = 0.0;
                self.rebuild();
                Out::redraw()
            }
            VK_TAB => {
                let tabs = tab_order();
                let at = tabs.iter().position(|t| *t == self.tab).unwrap_or(0) as i32;
                let next = (at + if shift { -1 } else { 1 }).rem_euclid(tabs.len() as i32) as usize;
                self.set_tab(tabs[next]);
                Out::redraw()
            }
            VK_RETURN => self.activate_selection(),
            VK_LEFT | VK_RIGHT | VK_UP | VK_DOWN => {
                self.move_selection(vk);
                Out::redraw()
            }
            VK_PRIOR | VK_NEXT => {
                let view = self.geo.view_bottom() - self.geo.y0 - self.geo.cell_h;
                self.scroll_by(if vk == VK_PRIOR { -view } else { view });
                let first_row = (self.scroll / self.geo.cell_h).ceil() as usize;
                self.sel =
                    Some((first_row * self.geo.cols).min(self.cells.len().saturating_sub(1)));
                Out::redraw()
            }
            _ => Out::default(),
        }
    }

    fn move_selection(&mut self, vk: u32) {
        if self.cells.is_empty() {
            return;
        }
        let cols = self.geo.cols as i32;
        let first_row = (self.scroll / self.geo.cell_h).ceil() as usize;
        let cur = self.sel.unwrap_or(first_row * cols as usize) as i32;
        let n = self.cells.len() as i32;
        let next = match vk {
            VK_LEFT => cur - 1,
            VK_RIGHT => cur + 1,
            VK_UP => cur - cols,
            _ => cur + cols,
        };
        let next = if self.sel.is_none() {
            cur
        } else {
            next.clamp(0, n - 1)
        };
        self.sel = Some(next as usize);
        self.reveal(next as usize);
    }

    fn activate_selection(&mut self) -> Out {
        let i = self.sel.unwrap_or(0);
        match self.cells.get(i).cloned() {
            Some(Cell::App(a)) => Out {
                launch: Some(a),
                close: true,
                ..Out::default()
            },
            Some(Cell::Folder { index, .. }) => {
                self.folder = Some(index);
                Out::redraw()
            }
            None => Out::default(),
        }
    }

    pub fn set_tab(&mut self, tab: Tab) {
        self.tab = tab;
        self.scroll = 0.0;
        self.sel = None;
        self.rebuild();
    }

    // -----------------------------------------------------------------------------------------
    // Pointer
    // -----------------------------------------------------------------------------------------

    fn app_at(&self, x: f32, y: f32) -> Option<(DragSrc, String)> {
        if let Some(f) = self.folder {
            let apps = self.folder_apps();
            let panel = folder_panel(&self.geo, apps.len());
            for (i, a) in apps.iter().enumerate() {
                if folder_cell(panel, i).contains(x, y) {
                    return Some((DragSrc::FolderApp { aumid: a.clone() }, a.clone()));
                }
            }
            let _ = f;
            return None;
        }
        let (global, _) = self.geo.slot_at(x, y, self.scroll)?;
        match self.cells.get(global)? {
            Cell::App(a) => Some((DragSrc::Cell(global), a.clone())),
            Cell::Folder { .. } => None,
        }
    }

    pub fn down(&mut self, x: f32, y: f32) -> Out {
        if self.menu.is_some() || self.confirm.is_some() {
            return Out::default();
        }
        if let Some((src, aumid)) = self.app_at(x, y) {
            self.drag = Some(Drag {
                src,
                aumid,
                start: (x, y),
                at: (x, y),
                active: false,
            });
        }
        Out::default()
    }

    pub fn moved(&mut self, x: f32, y: f32) -> Out {
        let Some(d) = &mut self.drag else {
            return Out::default();
        };
        d.at = (x, y);
        if !d.active {
            let (dx, dy) = (x - d.start.0, y - d.start.1);
            if dx * dx + dy * dy > DRAG_SLOP * DRAG_SLOP {
                d.active = true;
            } else {
                return Out::default();
            }
        }
        Out::redraw()
    }

    pub fn capture_lost(&mut self) -> Out {
        if self.drag.take().is_some_and(|d| d.active) {
            return Out::redraw();
        }
        Out::default()
    }

    /// The left button came up.
    pub fn up(&mut self, x: f32, y: f32) -> Out {
        if let Some(d) = self.drag.take() {
            if d.active {
                return self.drop_at(d, x, y);
            }
        }
        self.click(x, y)
    }

    fn click(&mut self, x: f32, y: f32) -> Out {
        // Confirmation box.
        if let Some(app) = self.confirm.clone() {
            if let Some((cancel, ok)) = &self.hits.confirm {
                if ok.contains(x, y) {
                    self.confirm = None;
                    return Out {
                        redraw: true,
                        uninstall: Some(app),
                        ..Out::default()
                    };
                }
                if cancel.contains(x, y) {
                    self.confirm = None;
                    return Out::redraw();
                }
            }
            return Out::default();
        }
        // Context menu.
        if let Some(m) = self.menu.take() {
            for (i, _) in MENU_ITEMS.iter().enumerate() {
                let b = Box2::new(m.x, m.y + 6.0 + i as f32 * MENU_ROW, MENU_W, MENU_ROW);
                if b.contains(x, y) {
                    return match i {
                        0 => Out {
                            launch: Some(m.aumid),
                            close: true,
                            ..Out::default()
                        },
                        _ => {
                            self.confirm = self.app(&m.aumid).cloned();
                            Out::redraw()
                        }
                    };
                }
            }
            return Out::redraw();
        }
        // The open folder.
        if self.folder.is_some() {
            let apps = self.folder_apps();
            let panel = folder_panel(&self.geo, apps.len());
            if let Some(t) = self.hits.folder_title {
                if t.contains(x, y) {
                    if let Some(Entry::Folder { name, .. }) =
                        self.folder.and_then(|f| self.arr.items.get(f))
                    {
                        self.renaming = Some(name.clone());
                        self.rename_fresh = true;
                    }
                    return Out::redraw();
                }
            }
            if self.renaming.is_some() {
                // Clicking elsewhere commits the name.
                return self.key(VK_RETURN, false);
            }
            if !panel.contains(x, y) {
                self.folder = None;
                return Out::redraw();
            }
            for (i, a) in apps.iter().enumerate() {
                if folder_cell(panel, i).contains(x, y) {
                    return Out {
                        launch: Some(a.clone()),
                        close: true,
                        ..Out::default()
                    };
                }
            }
            return Out::default();
        }
        // Tabs.
        for (b, t) in &self.hits.tabs {
            if b.contains(x, y) {
                self.set_tab(*t);
                return Out::redraw();
            }
        }
        // Cells.
        if let Some((global, _)) = self.geo.slot_at(x, y, self.scroll) {
            return match self.cells.get(global).cloned() {
                Some(Cell::App(a)) => Out {
                    launch: Some(a),
                    close: true,
                    ..Out::default()
                },
                Some(Cell::Folder { index, .. }) => {
                    self.folder = Some(index);
                    Out::redraw()
                }
                None => self.empty_click(),
            };
        }
        self.empty_click()
    }

    /// A click on empty background closes Launchpad, as on macOS.
    fn empty_click(&mut self) -> Out {
        Out {
            close: true,
            ..Out::default()
        }
    }

    pub fn right_click(&mut self, x: f32, y: f32) -> Out {
        if self.confirm.is_some() {
            return Out::default();
        }
        self.menu = None;
        if let Some((_, aumid)) = self.app_at(x, y) {
            let h = MENU_ITEMS.len() as f32 * MENU_ROW + 12.0;
            self.menu = Some(Menu {
                x: x.min(self.geo.w - MENU_W - 10.0),
                y: y.min(self.geo.h - h - 10.0),
                aumid,
            });
            return Out::redraw();
        }
        Out::default()
    }

    fn drop_at(&mut self, d: Drag, x: f32, y: f32) -> Out {
        let saved = Out {
            redraw: true,
            save: true,
            ..Out::default()
        };
        // Onto a category tab: the app now belongs there.
        for (b, t) in &self.hits.tabs {
            if b.contains(x, y) {
                if let Tab::Category(c) = t {
                    self.arr.set_category(&d.aumid, *c);
                    self.rebuild();
                    return saved;
                }
                return Out::redraw();
            }
        }
        // Out of an open folder onto the grid (or anywhere outside its panel).
        if let (DragSrc::FolderApp { aumid }, Some(f)) = (&d.src, self.folder) {
            let panel = folder_panel(&self.geo, self.folder_apps().len());
            if !panel.contains(x, y) {
                let to = self
                    .geo
                    .slot_at(x, y, self.scroll)
                    .map_or(self.arr.items.len(), |(s, _)| s);
                self.arr.take_out(f, aumid, to);
                self.folder = None;
                self.rebuild();
                return saved;
            }
            return Out::redraw();
        }
        // Within the grid.
        let DragSrc::Cell(from) = d.src else {
            return Out::redraw();
        };
        if !self.reorderable() {
            return Out::redraw();
        }
        let Some((slot, centre)) = self.geo.slot_at(x, y, self.scroll) else {
            return Out::redraw();
        };
        let to = slot.min(self.arr.items.len().saturating_sub(1));
        if to == from {
            return Out::redraw();
        }
        if centre && self.arr.merge(from, to).is_some() {
            self.rebuild();
            return saved;
        }
        self.arr.move_entry(from, to);
        self.rebuild();
        saved
    }

    pub fn say(&mut self, msg: impl Into<String>) {
        self.toast = Some((msg.into(), Instant::now()));
    }
}

pub fn tab_order() -> Vec<Tab> {
    std::iter::once(Tab::All)
        .chain(Category::ALL.into_iter().map(Tab::Category))
        .collect()
}
