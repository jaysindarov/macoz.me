//! The window switcher: hold the modifiers, press Tab to walk the list, let go to switch.

use macoz_core::geometry::Rect;
use macoz_core::mission::{self, Entry};
use macoz_core::text::Fonts;
use macoz_ui::{fill_round, text};
use macoz_winapi::layered::LayeredWindow;
use macoz_winapi::monitor::Monitor;
use macoz_winapi::{pointer, window_list};
use tiny_skia::Pixmap;
use tracing::warn;

use crate::gfx;
use crate::windows_state::State;

const CARD_W: f32 = 200.0;
const CARD_H: f32 = 150.0;
const GAP: f32 = 14.0;
const PAD: f32 = 22.0;
const MAX_VISIBLE: usize = 7;

pub struct Switcher {
    window: LayeredWindow,
    fonts: Fonts,
    pixels: Vec<u8>,
    entries: Vec<Entry>,
    selected: usize,
    open: bool,
    /// Modifier virtual keys the hotkey was pressed with; letting go of all commits.
    held: Vec<Vec<u16>>,
    esc_was_down: bool,
    arrows_were_down: (bool, bool),
}

impl Switcher {
    pub fn new() -> anyhow::Result<Self> {
        let window = LayeredWindow::create("MacozSwitcher", "Macoz window switcher")?;
        window.set_visible(false);
        Ok(Self {
            window,
            fonts: Fonts::load_system(),
            pixels: Vec::new(),
            entries: Vec::new(),
            selected: 0,
            open: false,
            held: Vec::new(),
            esc_was_down: false,
            arrows_were_down: (false, false),
        })
    }

    pub fn is_open(&self) -> bool {
        self.open
    }

    /// Hotkey pressed: open on the first press, step on the following ones.
    pub fn press(&mut self, mods: u32, backwards: bool, state: &mut State, monitor: Monitor) {
        if self.open {
            self.selected = mission::step(self.selected, self.entries.len(), backwards);
            self.render(state, monitor);
            return;
        }
        let entries = state.entries(false);
        tracing::debug!(windows = entries.len(), "switcher opening");
        if entries.len() < 2 {
            return;
        }
        // Pictures first, while nothing of ours is on screen, so the cards are current.
        let ids: Vec<_> = entries.iter().take(MAX_VISIBLE * 2).map(|e| e.id).collect();
        state.capture_many(&ids, 400, 300, 350);
        self.entries = entries;
        self.selected = mission::start_index(self.entries.len(), backwards);
        self.held = modifier_keys(mods);
        self.open = true;
        self.esc_was_down = true; // ignore an Escape held from before
        self.render(state, monitor);
    }

    /// 30 ms tick while open. Returns the window to activate when the modifiers are released.
    pub fn tick(&mut self, state: &mut State, monitor: Monitor) -> Option<Option<Entry>> {
        if !self.open {
            return None;
        }
        let down = |vk: u16| pointer::key_down(vk);
        if self
            .held
            .iter()
            .any(|group| !group.iter().any(|&k| down(k)))
        {
            return Some(self.close(true));
        }
        let esc = down(0x1B);
        if esc && !self.esc_was_down {
            return Some(self.close(false));
        }
        self.esc_was_down = esc;
        let (l, r) = (down(0x25), down(0x27));
        if (l && !self.arrows_were_down.0) || (r && !self.arrows_were_down.1) {
            self.selected = mission::step(self.selected, self.entries.len(), l);
            self.render(state, monitor);
        }
        self.arrows_were_down = (l, r);
        None
    }

    fn close(&mut self, commit: bool) -> Option<Entry> {
        tracing::debug!(commit, selected = self.selected, "switcher closing");
        self.open = false;
        self.window.set_visible(false);
        commit
            .then(|| self.entries.get(self.selected).cloned())
            .flatten()
    }

    fn render(&mut self, state: &mut State, mon: Monitor) {
        let s = mon.scale();
        let shown: Vec<&Entry> = self.entries.iter().collect();
        // Show a window of the list around the selection when there are many.
        let n = shown.len();
        // As many cards as fit in 90 % of the screen width.
        let fit =
            (((mon.rect.width() as f32 / s) * 0.9 - 2.0 * PAD + GAP) / (CARD_W + GAP)) as usize;
        let capacity = fit.clamp(2, MAX_VISIBLE);
        let visible = n.min(capacity);
        let first = if n <= MAX_VISIBLE {
            0
        } else {
            self.selected
                .saturating_sub(MAX_VISIBLE / 2)
                .min(n - MAX_VISIBLE)
        };
        let w = ((PAD * 2.0 + visible as f32 * CARD_W + (visible as f32 - 1.0) * GAP) * s) as u32;
        let h = ((PAD * 2.0 + CARD_H + 34.0) * s) as u32;
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        fill_round(
            &mut pm,
            macoz_core::panels::Box2::new(0.0, 0.0, w as f32 / s, h as f32 / s),
            22.0,
            (28, 28, 32, 238),
            s,
        );
        for (slot, e) in shown.iter().skip(first).take(visible).enumerate() {
            let x = PAD + slot as f32 * (CARD_W + GAP);
            let chosen = first + slot == self.selected;
            if chosen {
                fill_round(
                    &mut pm,
                    macoz_core::panels::Box2::new(x - 6.0, PAD - 8.0, CARD_W + 12.0, CARD_H + 48.0),
                    14.0,
                    (255, 255, 255, 48),
                    s,
                );
            }
            let area = Rect::new(
                ((x) * s) as i32,
                (PAD * s) as i32,
                ((x + CARD_W) * s) as i32,
                ((PAD + CARD_H - 30.0) * s) as i32,
            );
            let aspect = e.aspect();
            let (mut tw, mut th) = (area.width() as f32, area.width() as f32 / aspect);
            if th > area.height() as f32 {
                th = area.height() as f32;
                tw = th * aspect;
            }
            let tl = area.left as f32 + (area.width() as f32 - tw) / 2.0;
            let tt = area.top as f32 + (area.height() as f32 - th) / 2.0;
            let tile = Rect::new(tl as i32, tt as i32, (tl + tw) as i32, (tt + th) as i32);
            match state.pictures.get(&e.id) {
                Some(pic) => gfx::draw_rounded(&mut pm, pic, tile, 8.0 * s),
                None => fill_round(
                    &mut pm,
                    macoz_core::panels::Box2::new(
                        tile.left as f32 / s,
                        tile.top as f32 / s,
                        tile.width() as f32 / s,
                        tile.height() as f32 / s,
                    ),
                    8.0,
                    (255, 255, 255, 30),
                    s,
                ),
            }
            let program = e.program.clone();
            if let Some(icon) = state.icon(&program) {
                gfx::draw_icon(
                    &mut pm,
                    icon,
                    (x + CARD_W / 2.0) * s,
                    (PAD + CARD_H - 4.0) * s - 14.0 * s,
                    30.0 * s,
                );
            }
            let cy = (PAD + CARD_H + 24.0) * s;
            let title = self.fonts.fit(&e.title, 12.0 * s, CARD_W * s);
            let tw = self.fonts.measure(&title, 12.0 * s);
            text(
                &mut pm,
                &mut self.fonts,
                &title,
                (x + CARD_W / 2.0) * s - tw / 2.0,
                cy,
                12.0 * s,
                235,
                CARD_W * s + 6.0,
            );
        }
        gfx::to_bgra(&pm, &mut self.pixels);
        let r = mon.rect;
        let x = r.left + (r.width() - w as i32) / 2;
        let y = r.top + (r.height() - h as i32) / 2;
        tracing::debug!(x, y, w, h, shown = visible, "switcher render");
        self.window.unhide();
        if let Err(err) = self.window.present(x, y, w as i32, h as i32, &self.pixels) {
            warn!(error = %err, "could not show the switcher");
        }
    }
}

/// Each modifier as the keys that count as holding it (Win has a left and a right one).
/// Shift is not listed: it only reverses the direction.
fn modifier_keys(mods: u32) -> Vec<Vec<u16>> {
    use macoz_core::keys::{MOD_ALT, MOD_CONTROL, MOD_WIN};
    let mut v = Vec::new();
    if mods & MOD_CONTROL != 0 {
        v.push(vec![0x11]);
    }
    if mods & MOD_ALT != 0 {
        v.push(vec![0x12]);
    }
    if mods & MOD_WIN != 0 {
        v.push(vec![0x5B, 0x5C]);
    }
    v
}

/// Bring a chosen window forward.
pub fn activate(e: &Entry) {
    if window_list::foreground() != Some(e.id) {
        window_list::activate(e.id);
    }
}
