//! The translucent rectangle that shows where a dragged window will land.

use anyhow::Result;
use macoz_core::geometry::Rect;
use macoz_winapi::layered::LayeredWindow;
use tiny_skia::{FillRule, Paint, PathBuilder, Pixmap, Stroke, Transform};
use tracing::warn;

pub struct Ghost {
    window: LayeredWindow,
    shown: Option<Rect>,
}

impl Ghost {
    pub fn new() -> Result<Self> {
        let window = LayeredWindow::create("MacozSnapGhost", "Macoz snap preview")?;
        window.set_click_through();
        window.set_visible(false);
        Ok(Self {
            window,
            shown: None,
        })
    }

    /// Show the preview over `rect` (screen pixels). `scale` sizes the corner radius.
    pub fn show(&mut self, rect: Rect, scale: f32) {
        if self.shown == Some(rect) {
            return;
        }
        let (w, h) = (rect.width().max(1) as u32, rect.height().max(1) as u32);
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        let inset = 6.0 * scale;
        let radius = 12.0 * scale;
        if let Some(path) = rounded(inset, inset, w as f32 - inset, h as f32 - inset, radius) {
            let mut fill = Paint::default();
            fill.set_color_rgba8(255, 255, 255, 46);
            fill.anti_alias = true;
            pm.fill_path(&path, &fill, FillRule::Winding, Transform::identity(), None);
            let mut line = Paint::default();
            line.set_color_rgba8(255, 255, 255, 120);
            line.anti_alias = true;
            let stroke = Stroke {
                width: 1.5 * scale,
                ..Stroke::default()
            };
            pm.stroke_path(&path, &line, &stroke, Transform::identity(), None);
        }
        let mut pixels = pm.take();
        for px in pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        self.window.unhide();
        if let Err(err) = self
            .window
            .present(rect.left, rect.top, w as i32, h as i32, &pixels)
        {
            warn!(error = %err, "could not show the snap preview");
        }
        self.shown = Some(rect);
    }

    pub fn hide(&mut self) {
        if self.shown.take().is_some() {
            self.window.set_visible(false);
        }
    }
}

fn rounded(l: f32, t: f32, r: f32, b: f32, rad: f32) -> Option<tiny_skia::Path> {
    let rad = rad.min((r - l) / 2.0).min((b - t) / 2.0).max(0.0);
    let k = rad * 0.552_284_8;
    let mut p = PathBuilder::new();
    p.move_to(l + rad, t);
    p.line_to(r - rad, t);
    p.cubic_to(r - rad + k, t, r, t + rad - k, r, t + rad);
    p.line_to(r, b - rad);
    p.cubic_to(r, b - rad + k, r - rad + k, b, r - rad, b);
    p.line_to(l + rad, b);
    p.cubic_to(l + rad - k, b, l, b - rad + k, l, b - rad);
    p.line_to(l, t + rad);
    p.cubic_to(l, t + rad - k, l + rad - k, t, l + rad, t);
    p.close();
    p.finish()
}
