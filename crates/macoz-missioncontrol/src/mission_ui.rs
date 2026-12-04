//! Mission Control and App Exposé: a full-screen grid of windows with the Spaces bar on top.

use macoz_core::geometry::Rect;
use macoz_core::mission::{self, Entry, Tile};
use macoz_core::panels::Box2;
use macoz_core::spaces::Composites;
use macoz_core::text::Fonts;
use macoz_ui::{fill_round, line, text};
use macoz_winapi::layered::LayeredWindow;
use macoz_winapi::monitor::Monitor;
use macoz_winapi::{capture, desktops, window_list};
use tiny_skia::Pixmap;
use tracing::warn;

use crate::gfx;
use crate::windows_state::State;

const BAR_H: f32 = 132.0;
const THUMB_W: f32 = 168.0;
const THUMB_H: f32 = 105.0;
const BAR_GAP: f32 = 18.0;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Hit {
    Tile(usize),
    Desktop(usize),
    Add,
    Nothing,
}

pub struct Mission {
    window: LayeredWindow,
    fonts: Fonts,
    pixels: Vec<u8>,
    open: bool,
    expose: bool,
    all: Vec<Entry>,
    shown: Vec<Entry>,
    tiles: Vec<Tile>,
    bar: Vec<Rect>,
    add: Rect,
    view: usize,
    current: usize,
    count: usize,
    spaces: bool,
    selected: usize,
    mon: Option<Monitor>,
    composites: Composites,
    comp_pix: Vec<Option<Pixmap>>,
}

impl Mission {
    pub fn new() -> anyhow::Result<Self> {
        let window = LayeredWindow::create_input("MacozMission", "Macoz Mission Control")?;
        window.set_visible(false);
        Ok(Self {
            window,
            fonts: Fonts::load_system(),
            pixels: Vec::new(),
            open: false,
            expose: false,
            all: Vec::new(),
            shown: Vec::new(),
            tiles: Vec::new(),
            bar: Vec::new(),
            add: Rect::new(0, 0, 0, 0),
            view: 0,
            current: 0,
            count: 1,
            spaces: true,
            selected: 0,
            mon: None,
            composites: Composites::default(),
            comp_pix: Vec::new(),
        })
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    pub fn open(&mut self, expose: bool, state: &mut State, mon: Monitor) {
        if self.open {
            self.close();
            return;
        }
        // Without usable Spaces data there is one desktop and no bar.
        self.spaces = desktops::support() != macoz_core::spaces::Support::None;
        self.current = if self.spaces {
            desktops::current_index()
        } else {
            0
        };
        self.count = if self.spaces {
            desktops::count().max(self.current + 1)
        } else {
            1
        };
        // The picture of this desktop for the bar, taken before our own window is up.
        if let Some(pic) = capture::screen(mon.rect, 320, 200) {
            self.composites
                .store(self.current, pic.rgba.clone(), pic.width, pic.height);
            if self.comp_pix.len() <= self.current {
                self.comp_pix.resize(self.current + 1, None);
            }
            self.comp_pix[self.current] = gfx::to_pixmap(&pic);
        }
        self.composites.truncate(self.count);
        self.comp_pix.truncate(self.count);
        let mut all = state.entries(self.spaces);
        if !self.spaces {
            for e in &mut all {
                e.desktop = 0;
            }
        }
        if expose {
            if let Some(front) = window_list::foreground() {
                all = mission::only_program(&all, front);
            }
        }
        let ids: Vec<_> = all
            .iter()
            .filter(|e| e.desktop == self.current)
            .map(|e| e.id)
            .collect();
        state.capture_many(&ids, 640, 480, 600);
        state.prune(&all);
        // Sizes may have changed with new pictures.
        for e in &mut all {
            if let Some(p) = state.pictures.get(&e.id) {
                e.width = p.width() as i32;
                e.height = p.height() as i32;
            }
        }
        self.all = all;
        self.expose = expose;
        self.view = self.current;
        self.mon = Some(mon);
        self.selected = 0;
        self.open = true;
        self.layout();
        tracing::info!(
            windows = self.shown.len(),
            desktops = self.count,
            "Mission Control ready"
        );
        self.window.unhide();
        self.render(state);
        self.window.activate();
    }

    pub fn close(&mut self) {
        if self.open {
            self.open = false;
            self.window.set_visible(false);
        }
    }

    fn layout(&mut self) {
        let Some(mon) = self.mon else { return };
        let s = mon.scale();
        let (w, h) = (mon.rect.width(), mon.rect.height());
        self.shown = if self.expose {
            self.all.clone()
        } else {
            mission::on_desktop(&self.all, self.view)
        };
        // Desktop thumbnails, centred; the "+" after them.
        let (tw, th, gap) = (
            (THUMB_W * s) as i32,
            (THUMB_H * s) as i32,
            (BAR_GAP * s) as i32,
        );
        let add_w = (56.0 * s) as i32;
        let total = self.count as i32 * tw + (self.count as i32 - 1) * gap + gap + add_w;
        let mut x = (w - total) / 2;
        let top = (14.0 * s) as i32;
        self.bar.clear();
        for _ in 0..self.count {
            self.bar.push(Rect::new(x, top, x + tw, top + th));
            x += tw + gap;
        }
        self.add = Rect::new(x, top, x + add_w, top + th);
        if !self.spaces {
            self.bar.clear();
            self.add = Rect::new(0, 0, 0, 0);
        }
        let top_pad = if self.spaces { BAR_H + 24.0 } else { 60.0 };
        let area = Rect::new(
            (60.0 * s) as i32,
            (top_pad * s) as i32,
            w - (60.0 * s) as i32,
            h - (110.0 * s) as i32,
        );
        let aspects: Vec<f32> = self.shown.iter().map(|e| e.aspect()).collect();
        self.tiles = mission::grid(&aspects, area, (44.0 * s) as i32);
        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
    }

    fn hit(&self, x: i32, y: i32) -> Hit {
        if let Some(i) = self.bar.iter().position(|r| inside(*r, x, y)) {
            return Hit::Desktop(i);
        }
        if inside(self.add, x, y) {
            return Hit::Add;
        }
        mission::hit(&self.tiles, x, y).map_or(Hit::Nothing, Hit::Tile)
    }

    pub fn pointer_moved(&mut self, x: i32, y: i32, state: &mut State) {
        if !self.open {
            return;
        }
        let hit = self.hit(x, y);
        if let Hit::Tile(i) = hit {
            if i != self.selected {
                self.selected = i;
                self.render(state);
            }
        }
    }

    pub fn click(&mut self, x: i32, y: i32, state: &mut State) {
        if !self.open {
            return;
        }
        match self.hit(x, y) {
            Hit::Tile(i) => self.go(i),
            Hit::Desktop(d) => {
                // Pictures of other desktops are stale by nature; clicking goes there.
                self.close();
                desktops::switch_to(d);
            }
            Hit::Add => {
                self.close();
                desktops::add();
            }
            Hit::Nothing => self.close(),
        }
        let _ = state;
    }

    pub fn key(&mut self, vk: u32, state: &mut State) {
        if !self.open {
            return;
        }
        match vk {
            0x1B => self.close(),
            0x0D => self.go(self.selected),
            0x25..=0x28 => {
                self.selected = self.neighbour(vk);
                self.render(state);
            }
            _ => {}
        }
    }

    fn neighbour(&self, vk: u32) -> usize {
        let n = self.tiles.len();
        if n == 0 {
            return 0;
        }
        let cur = self.tiles[self.selected.min(n - 1)].rect;
        let (cx, cy) = ((cur.left + cur.right) / 2, (cur.top + cur.bottom) / 2);
        let mut best: Option<(i64, usize)> = None;
        for (i, t) in self.tiles.iter().enumerate() {
            let (tx, ty) = (
                (t.rect.left + t.rect.right) / 2,
                (t.rect.top + t.rect.bottom) / 2,
            );
            let (dx, dy) = ((tx - cx) as i64, (ty - cy) as i64);
            let ok = match vk {
                0x25 => dx < 0,
                0x27 => dx > 0,
                0x26 => dy < 0,
                _ => dy > 0,
            };
            if !ok {
                continue;
            }
            // Prefer motion along the key's axis, penalise drifting sideways.
            let d = if vk == 0x25 || vk == 0x27 {
                dx.abs() + dy.abs() * 3
            } else {
                dy.abs() + dx.abs() * 3
            };
            if best.map_or(true, |(b, _)| d < b) {
                best = Some((d, i));
            }
        }
        best.map_or(self.selected, |(_, i)| i)
    }

    fn go(&mut self, index: usize) {
        let Some(e) = self.shown.get(index).cloned() else {
            return;
        };
        self.close();
        if e.desktop != self.current {
            desktops::switch_to(e.desktop);
        }
        window_list::activate(e.id);
    }

    pub fn render(&mut self, state: &mut State) {
        let Some(mon) = self.mon else { return };
        let s = mon.scale();
        let (w, h) = (mon.rect.width() as u32, mon.rect.height() as u32);
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        pm.fill(tiny_skia::Color::from_rgba8(8, 8, 12, 205));
        // Spaces bar.
        for (i, r) in self.bar.iter().enumerate() {
            let sel = i == self.view;
            let bx = Box2::new(
                r.left as f32 / s,
                r.top as f32 / s,
                r.width() as f32 / s,
                r.height() as f32 / s,
            );
            fill_round(&mut pm, bx, 8.0, (255, 255, 255, 22), s);
            if let Some(Some(pic)) = self.comp_pix.get(i) {
                gfx::draw_rounded(&mut pm, pic, *r, 8.0 * s);
            }
            if sel || i == self.current {
                ring(
                    &mut pm,
                    *r,
                    if i == self.current {
                        (10, 132, 255, 255)
                    } else {
                        (255, 255, 255, 120)
                    },
                    s,
                );
            }
            let name = format!("Desktop {}", i + 1);
            let tw = self.fonts.measure(&name, 12.0 * s);
            text(
                &mut pm,
                &mut self.fonts,
                &name,
                (r.left + r.right) as f32 / 2.0 - tw / 2.0,
                r.bottom as f32 + 14.0 * s,
                12.0 * s,
                220,
                r.width() as f32 + 20.0,
            );
        }
        if self.spaces {
            let a = self.add;
            fill_round(
                &mut pm,
                Box2::new(
                    a.left as f32 / s,
                    a.top as f32 / s,
                    a.width() as f32 / s,
                    a.height() as f32 / s,
                ),
                8.0,
                (255, 255, 255, 22),
                s,
            );
            let (cx, cy) = (
                (a.left + a.right) as f32 / 2.0,
                (a.top + a.bottom) as f32 / 2.0,
            );
            line(
                &mut pm,
                &[(cx - 9.0 * s, cy), (cx + 9.0 * s, cy)],
                (255, 255, 255, 220),
                2.0 * s,
            );
            line(
                &mut pm,
                &[(cx, cy - 9.0 * s), (cx, cy + 9.0 * s)],
                (255, 255, 255, 220),
                2.0 * s,
            );
        }
        // Windows.
        for t in &self.tiles {
            let Some(e) = self.shown.get(t.index) else {
                continue;
            };
            let r = t.rect;
            match state.pictures.get(&e.id) {
                Some(pic) => gfx::draw_rounded(&mut pm, pic, r, 8.0 * s),
                None => {
                    let bx = Box2::new(
                        r.left as f32 / s,
                        r.top as f32 / s,
                        r.width() as f32 / s,
                        r.height() as f32 / s,
                    );
                    fill_round(&mut pm, bx, 8.0, (60, 60, 66, 255), s);
                    let program = e.program.clone();
                    if let Some(icon) = state.icon(&program) {
                        gfx::draw_icon(
                            &mut pm,
                            icon,
                            (r.left + r.right) as f32 / 2.0,
                            (r.top + r.bottom) as f32 / 2.0,
                            56.0 * s,
                        );
                    }
                }
            }
            if t.index == self.selected {
                ring(&mut pm, r, (255, 255, 255, 235), s);
            }
            let title = self.fonts.fit(&e.title, 13.0 * s, r.width() as f32);
            let tw = self.fonts.measure(&title, 13.0 * s);
            text(
                &mut pm,
                &mut self.fonts,
                &title,
                (r.left + r.right) as f32 / 2.0 - tw / 2.0,
                r.bottom as f32 + 18.0 * s,
                13.0 * s,
                240,
                r.width() as f32 + 12.0,
            );
        }
        if self.shown.is_empty() {
            let msg = "No windows on this desktop";
            let tw = self.fonts.measure(msg, 16.0 * s);
            text(
                &mut pm,
                &mut self.fonts,
                msg,
                w as f32 / 2.0 - tw / 2.0,
                h as f32 / 2.0,
                16.0 * s,
                200,
                600.0 * s,
            );
        }
        gfx::to_bgra(&pm, &mut self.pixels);
        if let Err(err) = self.window.present(
            mon.rect.left,
            mon.rect.top,
            w as i32,
            h as i32,
            &self.pixels,
        ) {
            warn!(error = %err, "could not show Mission Control");
        }
    }
}

fn inside(r: Rect, x: i32, y: i32) -> bool {
    x >= r.left && x < r.right && y >= r.top && y < r.bottom
}

fn ring(pm: &mut Pixmap, r: Rect, c: macoz_ui::Rgba, s: f32) {
    if let Some(path) = macoz_ui::rounded(
        r.left as f32 - 3.0 * s,
        r.top as f32 - 3.0 * s,
        r.width() as f32 + 6.0 * s,
        r.height() as f32 + 6.0 * s,
        10.0 * s,
    ) {
        pm.stroke_path(
            &path,
            &macoz_ui::paint(c),
            &macoz_ui::stroke(2.5 * s),
            tiny_skia::Transform::identity(),
            None,
        );
    }
}
