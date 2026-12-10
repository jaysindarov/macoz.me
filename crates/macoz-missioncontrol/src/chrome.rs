//! Title-bar colours for other programs' windows, and the macOS title bar and window buttons
//! (red, yellow, green) that replace Windows' minimize, maximize and close.

use std::collections::HashSet;

use macoz_core::geometry::Rect;
use macoz_core::panels::Box2;
use macoz_core::text::Fonts;
use macoz_core::titlebar::{self, Facts, Frame, Light};
use macoz_core::window::WindowId;
use macoz_ui::{fill_circle, fill_round, line, text_rgb, Rgba};
use macoz_winapi::layered::LayeredWindow;
use macoz_winapi::wm::{self, ButtonsOff, Chrome, Corners};
use tiny_skia::{FillRule, PathBuilder, Pixmap, Transform};
use tracing::{debug, info, warn};

use crate::gfx;

/// Recolours title bars to match Macoz's light or dark look, and puts them back on exit.
#[derive(Default)]
pub struct TitleBars {
    styled: HashSet<WindowId>,
    light: Option<bool>,
    backdrop: Option<macoz_core::config::Backdrop>,
    mica_supported: bool,
}

impl TitleBars {
    fn chrome(light: bool) -> Chrome {
        if light {
            Chrome {
                caption: Some(wm::colorref(BAR_LIGHT.0, BAR_LIGHT.1, BAR_LIGHT.2)),
                text: Some(wm::colorref(0x1D, 0x1D, 0x1F)),
                border: Some(wm::colorref(0xD8, 0xD8, 0xDC)),
                corners: Some(Corners::Round),
            }
        } else {
            Chrome {
                caption: Some(wm::colorref(BAR_DARK.0, BAR_DARK.1, BAR_DARK.2)),
                text: Some(wm::colorref(0xF2, 0xF2, 0xF7)),
                border: Some(wm::colorref(0x44, 0x44, 0x4A)),
                corners: Some(Corners::Round),
            }
        }
    }

    /// Style one window if it is the kind we style. The theme is re-read each time so a switch
    /// between light and dark repaints windows as they come to the front.
    /// Choose the backdrop to paint behind frames (ignored where Windows cannot).
    pub fn set_backdrop(
        &mut self,
        backdrop: macoz_core::config::Backdrop,
        caps: &macoz_winapi::Caps,
    ) {
        self.backdrop = Some(backdrop);
        self.mica_supported = caps.mica;
    }

    pub fn apply(&mut self, id: WindowId, blocklist: &[String]) {
        if !wm::snappable(id) {
            return;
        }
        if wm::program_name(id).is_some_and(|p| blocklist.contains(&p)) {
            return;
        }
        let light = wm::system_prefers_light();
        if self.light != Some(light) {
            self.light = Some(light);
            self.styled.clear();
        }
        if self.styled.insert(id) {
            wm::set_chrome(id, Self::chrome(light));
            wm::set_dark_frame(id, !light);
            use macoz_core::config::Backdrop as B;
            if self.mica_supported {
                let kind = match self.backdrop {
                    Some(B::Mica) => Some(wm::Backdrop::Mica),
                    Some(B::Acrylic) => Some(wm::Backdrop::Acrylic),
                    Some(B::Tabbed) => Some(wm::Backdrop::Tabbed),
                    _ => None,
                };
                if let Some(kind) = kind {
                    wm::set_backdrop(id, kind);
                }
            }
        }
    }

    /// Hand every colour back to Windows.
    pub fn reset(&mut self) {
        let default = Chrome {
            caption: Some(wm::COLOR_DEFAULT),
            text: Some(wm::COLOR_DEFAULT),
            border: Some(wm::COLOR_DEFAULT),
            corners: Some(Corners::Default),
        };
        for id in self.styled.drain() {
            wm::set_chrome(id, default);
            wm::set_dark_frame(id, false);
            if self.mica_supported {
                wm::set_backdrop(id, wm::Backdrop::Auto);
            }
        }
    }
}

/// macOS title-bar colours, shared by the bar we draw over the focused window and the colour
/// Windows is asked to paint every other title bar (`TitleBars`), so the two match.
pub const BAR_LIGHT: (u8, u8, u8) = (0xEC, 0xEC, 0xEC);
pub const BAR_DARK: (u8, u8, u8) = (0x2C, 0x2C, 0x2E);
const TITLE_LIGHT: Rgba = (0x4D, 0x4D, 0x4D, 255);
const TITLE_DARK: Rgba = (0xDF, 0xDF, 0xDF, 255);
/// Title size, logical pixels (macOS: 13 pt).
const TITLE_PX: f32 = 13.0;
/// Corner radius of a Windows 11 window, logical pixels.
const CORNER_R: f32 = 8.0;

/// Button fill and rim colours (red, yellow, green), and the glyph ink shown on hover.
const FILL: [Rgba; 3] = [
    (0xFF, 0x5F, 0x57, 255),
    (0xFE, 0xBC, 0x2E, 255),
    (0x28, 0xC8, 0x40, 255),
];
const RIM: [Rgba; 3] = [
    (0xE2, 0x46, 0x3F, 255),
    (0xE1, 0xA1, 0x16, 255),
    (0x14, 0xAE, 0x2E, 255),
];
const INK: [Rgba; 3] = [
    (0x4D, 0x00, 0x00, 230),
    (0x99, 0x57, 0x00, 230),
    (0x00, 0x64, 0x00, 230),
];

/// What a surface last showed, so a window being dragged only moves it instead of redrawing.
#[derive(Clone, PartialEq)]
struct Drawn {
    w: i32,
    h: i32,
    light: bool,
    detail: String,
}

/// One overlay surface and the pixels it last showed.
struct Surface {
    window: LayeredWindow,
    pixels: Vec<u8>,
    drawn: Option<Drawn>,
    shown: bool,
}

impl Surface {
    fn new(class: &str, title: &str) -> anyhow::Result<Self> {
        let window = LayeredWindow::create(class, title)?;
        window.set_visible(false);
        Ok(Self {
            window,
            pixels: Vec::new(),
            drawn: None,
            shown: false,
        })
    }

    fn hide(&mut self) {
        if self.shown {
            self.window.set_visible(false);
            self.shown = false;
        }
    }

    /// Show at `at`, redrawing with `draw` only when `key` differs from the last frame.
    fn show(&mut self, at: Rect, key: Drawn, draw: impl FnOnce(&mut Pixmap)) {
        let (w, h) = (at.width(), at.height());
        if w <= 0 || h <= 0 {
            return self.hide();
        }
        if self.drawn.as_ref() != Some(&key) {
            let Some(mut pm) = Pixmap::new(w as u32, h as u32) else {
                return;
            };
            draw(&mut pm);
            gfx::to_bgra(&pm, &mut self.pixels);
            self.drawn = Some(key);
        }
        self.window.unhide();
        if let Err(err) = self.window.present(at.left, at.top, w, h, &self.pixels) {
            warn!(error = %err, "could not show the window buttons");
        }
        self.shown = true;
    }
}

/// The macOS title bar and red, yellow and green buttons on the focused window, in place of
/// Windows' minimize, maximize and close buttons. See `macoz_core::titlebar` for the layout.
///
/// Two surfaces: `bar` covers a classic title bar (centred title) and lets every click through
/// to the window underneath, so moving, double-click-to-zoom and snapping behave as before;
/// `buttons` holds the three buttons and takes clicks. Windows' own buttons are switched off on
/// classic windows (`wm::hide_native_buttons`) and given back on exit.
pub struct Lights {
    bar: Surface,
    buttons: Surface,
    fonts: Fonts,
    target: Option<WindowId>,
    classic: bool,
    /// Round the cover's top-right corner (a custom title bar on a window that is not maximized).
    round_corner: bool,
    centres: [(f32, f32); 3],
    area: Rect,
    hover: bool,
    pressed: Option<Light>,
    scale: f32,
    /// Colour behind the buttons on a custom title bar, sampled from the screen: per window,
    /// size and theme, and again during the first moments (a window still animating open shows
    /// the wallpaper where its title bar will be).
    mask: Option<(WindowId, Rect, bool, Rgba, std::time::Instant)>,
    /// The whole-strip macOS title bar on File Explorer: its title and whether it is maximized.
    full: Option<(String, bool)>,
    /// When the bar was last pressed away from the buttons, for double-click-to-zoom.
    last_down: Option<std::time::Instant>,
    /// A drag of the whole-strip title bar: where the pointer was, on screen, last time.
    moving: Option<(i32, i32)>,
    /// Whether a window's program replaces its title strip (`titlebar::replaces_strip`).
    strip_cache: std::collections::HashMap<WindowId, (bool, String)>,
    /// Windows whose own buttons are switched off, to give back on exit.
    stripped: HashSet<WindowId>,
    /// Windows that refused (run as administrator): masked instead, never asked again.
    refused: HashSet<WindowId>,
    /// Windows with a title bar but no buttons of their own to begin with.
    bare: HashSet<WindowId>,
}

/// Windows whose own buttons are switched off, one handle per line, so a window manager that
/// crashed hands them back (or takes them over) when it starts again.
fn ledger() -> Option<std::path::PathBuf> {
    macoz_core::paths::data_dir()
        .ok()
        .map(|d| d.join("window-buttons.txt"))
}

impl Lights {
    /// `active`: whether the buttons are on this session. Windows a previous run left without
    /// their own buttons are taken over when they are, and given their buttons back when not.
    pub fn new(active: bool) -> anyhow::Result<Self> {
        let bar = Surface::new("MacozTitleBar", "Macoz title bar")?;
        bar.window.set_click_through();
        let mut left_over = HashSet::new();
        if let Some(path) = ledger() {
            if let Ok(text) = std::fs::read_to_string(&path) {
                for id in text
                    .lines()
                    .filter_map(|l| l.trim().parse().ok())
                    .map(WindowId)
                {
                    if active {
                        left_over.insert(id);
                    } else {
                        wm::restore_native_buttons(id);
                    }
                }
                if !active {
                    let _ = std::fs::remove_file(&path);
                }
            }
        }
        Ok(Self {
            bar,
            buttons: Surface::new("MacozLights", "Macoz window buttons")?,
            fonts: Fonts::load_system(),
            target: None,
            classic: false,
            round_corner: false,
            centres: [(0.0, 0.0); 3],
            area: Rect::new(0, 0, 0, 0),
            hover: false,
            pressed: None,
            scale: 1.0,
            mask: None,
            full: None,
            last_down: None,
            moving: None,
            strip_cache: std::collections::HashMap::new(),
            stripped: left_over,
            refused: HashSet::new(),
            bare: HashSet::new(),
        })
    }

    fn save_ledger(&self) {
        let Some(path) = ledger() else { return };
        if self.stripped.is_empty() {
            let _ = std::fs::remove_file(&path);
            return;
        }
        let text: String = self
            .stripped
            .iter()
            .map(|id| format!("{}\n", id.0))
            .collect();
        if let Err(err) = std::fs::write(&path, text) {
            warn!(error = %err, "could not record which windows lost their buttons");
        }
    }

    pub fn visible(&self) -> bool {
        self.target.is_some()
    }

    pub fn hide(&mut self) {
        self.target = None;
        self.hover = false;
        self.pressed = None;
        self.bar.hide();
        self.buttons.hide();
    }

    /// A window closed: stop tracking it.
    pub fn forget(&mut self, id: WindowId) {
        if self.stripped.remove(&id) {
            self.save_ledger();
        }
        self.refused.remove(&id);
        self.bare.remove(&id);
        self.strip_cache.remove(&id);
        if self.mask.is_some_and(|m| m.0 == id) {
            self.mask = None;
        }
        if self.target == Some(id) {
            self.hide();
        }
    }

    /// Give every window its own buttons back (exit, or the kill switch).
    pub fn restore_all(&mut self) {
        self.hide();
        for id in self.stripped.drain() {
            wm::restore_native_buttons(id);
        }
        self.save_ledger();
    }

    /// Read what classify needs about `id`.
    fn facts(&mut self, id: WindowId, visible: Rect, scale: f32) -> Option<Facts> {
        let t = wm::title_facts(id)?;
        let replace_strip = self
            .strip_cache
            .entry(id)
            .or_insert_with(|| {
                let program = wm::program_name(id).unwrap_or_default();
                (titlebar::replaces_strip(&program), program)
            })
            .0;
        Some(Facts {
            visible,
            title_bar: t.title_bar,
            client_top: t.client_top,
            buttons: t.buttons,
            native_buttons_off: self.stripped.contains(&id) || self.bare.contains(&id),
            replace_strip,
            scale,
        })
    }

    /// Put the title bar and buttons on `id` (or hide them when `None`).
    pub fn show_on(&mut self, id: Option<WindowId>, dpi_scale: f32) {
        let Some(id) = id else { return self.hide() };
        let Some(visible) = wm::visible_rect(id) else {
            return self.hide();
        };
        let s = dpi_scale;
        let Some(mut facts) = self.facts(id, visible, s) else {
            return self.hide();
        };
        // A classic title bar loses Windows' buttons the first time it is in front.
        let classic_shape = facts
            .title_bar
            .is_some_and(|tb| facts.client_top >= tb.bottom.min(visible.bottom) - (2.0 * s) as i32);
        let known =
            self.stripped.contains(&id) || self.refused.contains(&id) || self.bare.contains(&id);
        if classic_shape && !known {
            match wm::hide_native_buttons(id) {
                ButtonsOff::Changed => {
                    self.stripped.insert(id);
                    self.save_ledger();
                    facts.native_buttons_off = true;
                }
                ButtonsOff::AlreadyOff => {
                    self.bare.insert(id);
                    facts.native_buttons_off = true;
                }
                ButtonsOff::Refused => {
                    info!(
                        window = id.0,
                        "window keeps its own buttons (runs as administrator?)"
                    );
                    self.refused.insert(id);
                }
            }
        }
        let frame = titlebar::classify(facts);
        debug!(window = id.0, ?facts, ?frame, "window buttons");
        let Some(frame) = frame else {
            return self.hide();
        };
        let new_target = self.target != Some(id);
        if new_target {
            self.hover = false;
            self.pressed = None;
        }
        self.target = Some(id);
        self.scale = s;
        let light = wm::system_prefers_light();
        match frame {
            Frame::Classic { bar } => {
                self.classic = true;
                self.full = None;
                self.round_corner = false;
                self.draw_bar(id, bar, light, wm::is_maximized(id));
                let area = Rect::new(
                    bar.left,
                    bar.top,
                    bar.left + titlebar::group_width(s),
                    bar.bottom,
                );
                self.place_buttons(area, None, light);
            }
            Frame::Full { bar } => {
                // File Explorer: its tab row becomes a macOS title bar in the colour of the
                // toolbar under it, so the two read as one, as in Finder.
                self.classic = true;
                self.round_corner = false;
                self.bar.hide();
                let sample = (bar.left + (6.0 * s) as i32, bar.bottom + (4.0 * s) as i32);
                let colour = self.mask_colour(id, bar, sample, light);
                let program = self
                    .strip_cache
                    .get(&id)
                    .map(|c| c.1.clone())
                    .unwrap_or_default();
                let title = titlebar::display_title(&wm::title(id), &program);
                self.full = Some((title, wm::is_maximized(id)));
                self.place_buttons(bar, Some(colour), light);
            }
            Frame::Custom { buttons } => {
                self.classic = false;
                self.full = None;
                // Leave the window's own 1 px top border visible above the cover.
                let edge = (s.round() as i32).max(1);
                let buttons = Rect::new(
                    buttons.left,
                    buttons.top + edge,
                    buttons.right,
                    buttons.bottom,
                );
                self.bar.hide();
                // Just left of the buttons, a little below the top edge: the empty drag area.
                let sample = (
                    buttons.left - (4.0 * s) as i32,
                    buttons.top + (buttons.height() / 2).min((8.0 * s) as i32),
                );
                let colour = self.mask_colour(id, buttons, sample, light);
                // The cover meets the window's rounded top-right corner; round it to match.
                self.round_corner = !wm::is_maximized(id) && buttons.right >= visible.right - 1;
                self.place_buttons(buttons, Some(colour), light);
            }
        }
        // The buttons sit above the bar (both are topmost; the order is set once per window).
        if new_target {
            self.buttons.window.raise();
        }
    }

    /// The program's own colour at screen point `sample`, for painting over part of its title
    /// strip. Read once per window, size and theme, and read again while the window is new.
    fn mask_colour(&mut self, id: WindowId, area: Rect, sample: (i32, i32), light: bool) -> Rgba {
        if let Some((mid, rect, was_light, c, at)) = self.mask {
            let same_size = rect.width() == area.width() && rect.height() == area.height();
            if mid == id && same_size && was_light == light && !young(at) {
                return c;
            }
        }
        let (r, g, b) = wm::screen_pixel(sample.0, sample.1).unwrap_or(if light {
            BAR_LIGHT
        } else {
            BAR_DARK
        });
        let c = (r, g, b, 255);
        let at = match self.mask {
            Some((mid, _, _, _, at)) if mid == id => at,
            _ => std::time::Instant::now(),
        };
        self.mask = Some((id, area, light, c, at));
        c
    }

    /// Whether the colour under the buttons is still being settled: the caller should refresh
    /// again shortly.
    pub fn wants_refresh(&self) -> bool {
        self.target.is_some() && self.mask.is_some_and(|m| young(m.4))
    }

    fn draw_bar(&mut self, id: WindowId, bar: Rect, light: bool, maximized: bool) {
        let s = self.scale;
        let title = wm::title(id);
        let key = Drawn {
            w: bar.width(),
            h: bar.height(),
            light,
            detail: format!("{maximized}{title}"),
        };
        let fonts = &mut self.fonts;
        self.bar.show(bar, key, |pm| {
            let (w, h) = (pm.width() as f32, pm.height() as f32);
            let (r, g, b) = if light { BAR_LIGHT } else { BAR_DARK };
            let radius = if maximized { 0.0 } else { CORNER_R * s };
            if let Some(path) = top_rounded(w, h, radius) {
                pm.fill_path(
                    &path,
                    &macoz_ui::paint((r, g, b, 255)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            // Hairline under the bar, as on macOS.
            let hair = if light { (0, 0, 0, 28) } else { (0, 0, 0, 140) };
            let hh = s.max(1.0).round();
            fill_round(pm, Box2::new(0.0, h - hh, w, hh), 0.0, hair, 1.0);
            // The title, centred on the window, kept clear of the buttons.
            let px = TITLE_PX * s;
            let clear = titlebar::group_width(s) as f32 + 8.0 * s;
            let max_w = (w - 2.0 * clear).max(0.0);
            if max_w > 20.0 * s && !title.is_empty() {
                let fitted = fonts.fit(&title, px, max_w);
                let tw = fonts.measure(&fitted, px);
                let ink = if light { TITLE_LIGHT } else { TITLE_DARK };
                text_rgb(pm, fonts, &fitted, (w - tw) / 2.0, h / 2.0, px, ink, max_w);
            }
        });
    }

    fn place_buttons(&mut self, area: Rect, mask: Option<Rgba>, light: bool) {
        let s = self.scale;
        self.area = area;
        self.centres = titlebar::centres(self.classic, area.width(), area.height(), s);
        let centres = self.centres;
        let (hover, pressed) = (self.hover, self.pressed);
        let key = Drawn {
            w: area.width(),
            h: area.height(),
            light,
            detail: format!(
                "{hover}{pressed:?}{mask:?}{}{}{:?}",
                self.classic, self.round_corner, self.full
            ),
        };
        let corner = if self.round_corner { CORNER_R * s } else { 0.0 };
        let full = self.full.clone();
        let fonts = &mut self.fonts;
        self.buttons.show(area, key, |pm| {
            if let (Some(c), Some((title, maximized))) = (mask, &full) {
                // A whole macOS title bar: rounded top corners, the name centred.
                let (w, h) = (pm.width() as f32, pm.height() as f32);
                let radius = if *maximized { 0.0 } else { CORNER_R * s };
                if let Some(path) = top_rounded(w, h, radius) {
                    pm.fill_path(
                        &path,
                        &macoz_ui::paint(c),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
                let px = TITLE_PX * s;
                let clear = titlebar::group_width(s) as f32 + 8.0 * s;
                let max_w = (w - 2.0 * clear).max(0.0);
                if max_w > 20.0 * s && !title.is_empty() {
                    let fitted = fonts.fit(title, px, max_w);
                    let tw = fonts.measure(&fitted, px);
                    let ink = if light { TITLE_LIGHT } else { TITLE_DARK };
                    text_rgb(pm, fonts, &fitted, (w - tw) / 2.0, h / 2.0, px, ink, max_w);
                }
            } else if let Some(c) = mask {
                let (w, h) = (pm.width() as f32, pm.height() as f32);
                if let Some(path) = top_right_rounded(w, h, corner) {
                    pm.fill_path(
                        &path,
                        &macoz_ui::paint(c),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
            for (i, &(cx, cy)) in centres.iter().enumerate() {
                draw_light(
                    pm,
                    i,
                    cx,
                    cy,
                    s,
                    hover,
                    pressed == Some(titlebar::LIGHTS[i]),
                );
            }
        });
    }

    fn redraw_buttons(&mut self) {
        if self.target.is_none() {
            return;
        }
        let light = wm::system_prefers_light();
        let mask = if self.classic && self.full.is_none() {
            None
        } else {
            self.mask.map(|m| m.3)
        };
        self.place_buttons(self.area, mask, light);
    }

    /// The pointer moved over the buttons surface (surface coordinates).
    pub fn pointer_moved(&mut self, x: i32, y: i32) {
        if self.target.is_none() {
            return;
        }
        if self.moving.is_some() {
            self.drag_to_pointer();
            return;
        }
        // macOS shows the glyphs on all three as soon as the pointer is over the group.
        let width = if self.full.is_some() {
            titlebar::group_width(self.scale)
        } else {
            self.area.width()
        };
        let over = (0..width).contains(&x) && (0..self.area.height()).contains(&y);
        if over != self.hover {
            self.hover = over;
            self.redraw_buttons();
        }
    }

    pub fn pointer_left(&mut self) {
        if self.moving.is_some() {
            // Leaving the bar mid-drag is normal (the pointer outruns the redraw); the capture
            // keeps the moves coming.
            return;
        }
        if self.hover || self.pressed.is_some() {
            self.hover = false;
            self.pressed = None;
            self.redraw_buttons();
        }
    }

    pub fn pointer_down(&mut self, x: i32, y: i32) {
        self.pressed = titlebar::hit(&self.centres, x as f32, y as f32, self.scale);
        if self.pressed.is_some() {
            self.redraw_buttons();
            return;
        }
        // Elsewhere on a whole-strip title bar: drag the window, or zoom on a double-click.
        let (Some(id), true) = (self.target, self.full.is_some()) else {
            return;
        };
        let now = std::time::Instant::now();
        let double = self
            .last_down
            .is_some_and(|t| now.duration_since(t) < std::time::Duration::from_millis(450));
        if double {
            self.last_down = None;
            self.moving = None;
            self.buttons.window.release_capture();
            macoz_winapi::window_anim::zoom(id, || self.hide());
        } else {
            self.last_down = Some(now);
            // Move the window ourselves while the button is held (Explorer ignores a move
            // handed over from another program). A maximized window stays put, as on macOS.
            if !wm::is_maximized(id) {
                self.moving = macoz_winapi::pointer::cursor();
            }
        }
    }

    /// Follow the pointer while the whole-strip title bar is being dragged.
    fn drag_to_pointer(&mut self) {
        let (Some(id), Some((px, py))) = (self.target, self.moving) else {
            return;
        };
        let Some((x, y)) = macoz_winapi::pointer::cursor() else {
            return;
        };
        if (x, y) != (px, py) {
            wm::move_by(id, x - px, y - py);
            self.moving = Some((x, y));
        }
    }

    /// The press ended or was taken away: stop moving the window.
    pub fn end_press(&mut self) {
        self.moving = None;
    }

    /// A click at surface coordinates: the button it lands on does its job. As on macOS, a
    /// press that slides off its button before release does nothing.
    pub fn click(&mut self, x: i32, y: i32) {
        let Some(id) = self.target else { return };
        if self.moving.take().is_some() {
            return;
        }
        let hit = titlebar::hit(&self.centres, x as f32, y as f32, self.scale);
        let pressed = self.pressed.take();
        if let Some(light) = hit.filter(|h| pressed.map_or(true, |p| p == *h)) {
            use macoz_winapi::window_anim;
            match light {
                // Our bar stays up until the animation's picture covers the window, so
                // Windows' own frame never shows in between.
                Light::Close => window_anim::close(id, || self.hide()),
                Light::Minimize => window_anim::minimize(id, None, || self.hide()),
                Light::Zoom => window_anim::zoom(id, || self.hide()),
            }
            return;
        }
        self.redraw_buttons();
    }
}

/// Less than a second and a bit since `at`.
fn young(at: std::time::Instant) -> bool {
    at.elapsed() < std::time::Duration::from_millis(1200)
}

/// A rectangle whose top two corners are rounded by `r`.
fn top_rounded(w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, h);
    pb.line_to(0.0, r);
    pb.quad_to(0.0, 0.0, r, 0.0);
    pb.line_to(w - r, 0.0);
    pb.quad_to(w, 0.0, w, r);
    pb.line_to(w, h);
    pb.close();
    pb.finish()
}

/// A rectangle whose top-right corner is rounded by `r`.
fn top_right_rounded(w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = PathBuilder::new();
    pb.move_to(0.0, 0.0);
    pb.line_to(w - r, 0.0);
    pb.quad_to(w, 0.0, w, r);
    pb.line_to(w, h);
    pb.line_to(0.0, h);
    pb.close();
    pb.finish()
}

fn fill_poly(pm: &mut Pixmap, pts: &[(f32, f32)], c: Rgba) {
    let mut pb = PathBuilder::new();
    let Some((&(x0, y0), rest)) = pts.split_first() else {
        return;
    };
    pb.move_to(x0, y0);
    for &(x, y) in rest {
        pb.line_to(x, y);
    }
    pb.close();
    if let Some(path) = pb.finish() {
        pm.fill_path(
            &path,
            &macoz_ui::paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// One button: a rimmed disc, with its glyph while the pointer is over the group, darker while
/// pressed.
fn draw_light(pm: &mut Pixmap, i: usize, cx: f32, cy: f32, s: f32, hover: bool, pressed: bool) {
    let r = titlebar::LIGHT_R * s;
    fill_circle(pm, cx, cy, r, RIM[i]);
    fill_circle(pm, cx, cy, r - 0.6 * s, FILL[i]);
    if pressed {
        fill_circle(pm, cx, cy, r, (0, 0, 0, 50));
    }
    if !hover {
        return;
    }
    let ink = INK[i];
    let w = 1.1 * s;
    match i {
        0 => {
            let a = 2.6 * s;
            line(pm, &[(cx - a, cy - a), (cx + a, cy + a)], ink, w);
            line(pm, &[(cx - a, cy + a), (cx + a, cy - a)], ink, w);
        }
        1 => {
            let a = 3.2 * s;
            line(pm, &[(cx - a, cy), (cx + a, cy)], ink, w * 1.2);
        }
        _ => {
            // Two triangles pointing at opposite corners: the macOS full-size glyph.
            let (a, b) = (3.0 * s, 1.0 * s);
            fill_poly(
                pm,
                &[(cx - a, cy - a), (cx + b, cy - a), (cx - a, cy + b)],
                ink,
            );
            fill_poly(
                pm,
                &[(cx + a, cy + a), (cx - b, cy + a), (cx + a, cy - b)],
                ink,
            );
        }
    }
}
