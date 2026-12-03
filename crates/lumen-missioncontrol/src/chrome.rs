//! Title-bar colours for other programs' windows, and the experimental traffic lights.

use std::collections::HashSet;

use lumen_core::geometry::Rect;
use lumen_core::window::WindowId;
use lumen_ui::{fill_circle, line};
use lumen_winapi::layered::LayeredWindow;
use lumen_winapi::wm::{self, Chrome, Corners, SysCommand};
use tiny_skia::Pixmap;
use tracing::warn;

use crate::gfx;

/// Recolours title bars to match Lumen's light or dark look, and puts them back on exit.
#[derive(Default)]
pub struct TitleBars {
    styled: HashSet<WindowId>,
    light: Option<bool>,
    backdrop: Option<lumen_core::config::Backdrop>,
    mica_supported: bool,
}

impl TitleBars {
    fn chrome(light: bool) -> Chrome {
        if light {
            Chrome {
                caption: Some(wm::colorref(0xF2, 0xF2, 0xF4)),
                text: Some(wm::colorref(0x1D, 0x1D, 0x1F)),
                border: Some(wm::colorref(0xD8, 0xD8, 0xDC)),
                corners: Some(Corners::Round),
            }
        } else {
            Chrome {
                caption: Some(wm::colorref(0x2A, 0x2A, 0x2E)),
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
        backdrop: lumen_core::config::Backdrop,
        caps: &lumen_winapi::Caps,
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
            use lumen_core::config::Backdrop as B;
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

const LIGHT_R: f32 = 6.5;
const SPACING: f32 = 20.0;

/// Red, yellow and green buttons over the left of the focused window's title bar.
pub struct Lights {
    window: LayeredWindow,
    pixels: Vec<u8>,
    target: Option<WindowId>,
    area: Rect,
    hover: bool,
    scale: f32,
}

impl Lights {
    pub fn new() -> anyhow::Result<Self> {
        let window = LayeredWindow::create("LumenLights", "Lumen window buttons")?;
        window.set_visible(false);
        Ok(Self {
            window,
            pixels: Vec::new(),
            target: None,
            area: Rect::new(0, 0, 0, 0),
            hover: false,
            scale: 1.0,
        })
    }

    pub fn target(&self) -> Option<WindowId> {
        self.target
    }

    pub fn visible(&self) -> bool {
        self.target.is_some()
    }

    pub fn hide(&mut self) {
        if self.target.take().is_some() {
            self.window.set_visible(false);
        }
    }

    /// Put the buttons on `id`'s title bar (or hide them when `None`).
    pub fn show_on(&mut self, id: Option<WindowId>, dpi_scale: f32) {
        let Some(id) = id else { return self.hide() };
        let Some(rect) = wm::visible_rect(id) else {
            return self.hide();
        };
        if wm::is_maximized(id) || rect.width() < 220 {
            return self.hide();
        }
        self.target = Some(id);
        self.scale = dpi_scale;
        let s = dpi_scale;
        let (w, h) = ((78.0 * s) as i32, (24.0 * s) as i32);
        let cap = wm::caption_height(id);
        let x = rect.left + (10.0 * s) as i32;
        let y = rect.top + ((cap - h) / 2).max(0) + (2.0 * s) as i32;
        self.area = Rect::new(x, y, x + w, y + h);
        self.draw();
    }

    fn draw(&mut self) {
        let s = self.scale;
        let (w, h) = (self.area.width() as u32, self.area.height() as u32);
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        let cy = h as f32 / 2.0;
        let colours = [(255, 95, 87, 255), (254, 188, 46, 255), (40, 200, 64, 255)];
        for (i, c) in colours.iter().enumerate() {
            let cx = (12.0 + i as f32 * SPACING) * s;
            fill_circle(&mut pm, cx, cy, LIGHT_R * s, *c);
            if self.hover {
                let ink = (60, 20, 20, 190);
                let r = 2.6 * s;
                match i {
                    0 => {
                        line(&mut pm, &[(cx - r, cy - r), (cx + r, cy + r)], ink, 1.2 * s);
                        line(&mut pm, &[(cx - r, cy + r), (cx + r, cy - r)], ink, 1.2 * s);
                    }
                    1 => line(&mut pm, &[(cx - r, cy), (cx + r, cy)], ink, 1.2 * s),
                    _ => {
                        line(&mut pm, &[(cx - r, cy + r), (cx + r, cy - r)], ink, 1.2 * s);
                    }
                }
            }
        }
        gfx::to_bgra(&pm, &mut self.pixels);
        self.window.unhide();
        if let Err(err) = self.window.present(
            self.area.left,
            self.area.top,
            w as i32,
            h as i32,
            &self.pixels,
        ) {
            warn!(error = %err, "could not show the window buttons");
        }
    }

    /// Which button a screen point is on.
    fn button_at(&self, x: i32, y: i32) -> Option<SysCommand> {
        let s = self.scale;
        let (lx, ly) = ((x - self.area.left) as f32, (y - self.area.top) as f32);
        let cy = self.area.height() as f32 / 2.0;
        if (ly - cy).abs() > (LIGHT_R + 3.0) * s {
            return None;
        }
        [SysCommand::Close, SysCommand::Minimize, SysCommand::Zoom]
            .into_iter()
            .enumerate()
            .find(|(i, _)| (lx - (12.0 + *i as f32 * SPACING) * s).abs() <= (LIGHT_R + 3.0) * s)
            .map(|(_, c)| c)
    }

    pub fn pointer_moved(&mut self, x: i32, y: i32) {
        let over = self.target.is_some()
            && self
                .button_at(x + self.area.left, y + self.area.top)
                .is_some()
            || (self.target.is_some()
                && (0..self.area.width()).contains(&x)
                && (0..self.area.height()).contains(&y));
        if over != self.hover && self.target.is_some() {
            self.hover = over;
            self.draw();
        }
    }

    /// A click at client coordinates.
    pub fn click(&mut self, x: i32, y: i32) {
        let Some(id) = self.target else { return };
        if let Some(cmd) = self.button_at(x + self.area.left, y + self.area.top) {
            wm::sys_command(id, cmd);
        }
    }
}
