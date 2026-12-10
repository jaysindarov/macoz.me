//! Frosted glass: panels and cards that show a blurred, tinted view of what is behind them.
//!
//! Windows will not give a per-pixel-alpha layered window (all of Macoz's surfaces) a system
//! blur, so the glass is made here. Just before a surface opens, its owner takes a small
//! picture of the screen (`macoz_winapi::capture::screen`, about a quarter of full size), hands
//! it to [`Backdrop::from_capture`], which blurs it and lifts its saturation the way macOS
//! "vibrancy" does, and installs it with [`set_backdrop`]. From then on [`panel_body`]
//! (crate root) and [`glass`] paint that blurred picture inside their rounded shapes, so
//! corners stay anti-aliased, shadows stay soft and every card can be its own pane of glass.
//!
//! It is a snapshot: windows moving behind an open panel do not move in its glass. Panels,
//! Spotlight and Launchpad are open for seconds, so that is the trade made for exact shapes and
//! no undocumented Windows calls.

use std::cell::RefCell;

use tiny_skia::{
    FillRule, FilterQuality, IntSize, Paint, Path, Pattern, Pixmap, SpreadMode, Transform,
};

use crate::{paint, rounded, stroke, Rgba};
use macoz_core::panels::Box2;

/// A blurred picture of a screen area, and where it sits on the screen.
pub struct Backdrop {
    img: Pixmap,
    /// Screen position of the picture's top-left, physical pixels.
    left: f32,
    top: f32,
    /// Screen pixels per picture pixel.
    k: f32,
}

impl Backdrop {
    /// Blur a screen capture (straight RGBA, `w` × `h`) of the screen area whose top-left is
    /// (`left`, `top`) and which is `screen_w` physical pixels wide.
    pub fn from_capture(
        rgba: &[u8],
        w: u32,
        h: u32,
        left: i32,
        top: i32,
        screen_w: i32,
    ) -> Option<Self> {
        if w == 0 || h == 0 || rgba.len() != (w * h * 4) as usize {
            return None;
        }
        let k = screen_w as f32 / w as f32;
        let mut data = rgba.to_vec();
        // About 30 screen pixels of blur, whatever the capture's scale.
        let radius = ((30.0 / k).round() as usize).clamp(2, 24);
        for _ in 0..3 {
            box_blur(&mut data, w as usize, h as usize, radius);
        }
        saturate(&mut data, 1.45);
        for px in data.chunks_exact_mut(4) {
            px[3] = 255;
        }
        let img = Pixmap::from_vec(data, IntSize::from_wh(w, h)?)?;
        Some(Self {
            img,
            left: left as f32,
            top: top as f32,
            k,
        })
    }
}

thread_local! {
    static BACKDROP: RefCell<Option<Backdrop>> = const { RefCell::new(None) };
    /// Screen position of the surface being drawn, physical pixels.
    static ORIGIN: RefCell<(f32, f32)> = const { RefCell::new((0.0, 0.0)) };
}

/// Install (or with `None`, remove) the picture glass is made of, for this thread's surfaces.
pub fn set_backdrop(b: Option<Backdrop>) {
    BACKDROP.with(|cell| *cell.borrow_mut() = b);
}

/// Whether glass has a picture to show; without one, surfaces draw their solid look.
pub fn has_backdrop() -> bool {
    BACKDROP.with(|cell| cell.borrow().is_some())
}

/// Where the surface being drawn sits on screen (its window's top-left), so its glass lines up
/// with what is behind it. Set before drawing each frame.
pub fn set_surface_origin(x: i32, y: i32) {
    ORIGIN.with(|o| *o.borrow_mut() = (x as f32, y as f32));
}

/// The tint laid over the blur: dark glass like macOS's dark mode.
pub const TINT_DARK: Rgba = (28, 28, 32, 150);
/// A lighter, thinner tint for cards that sit on bare desktop (widgets, notifications).
pub const TINT_CARD: Rgba = (36, 36, 42, 128);

/// Fill `path` (surface pixels) with glass: the blurred backdrop, then `tint`. Returns false
/// (drawing nothing) when there is no backdrop.
pub fn fill_glass(pm: &mut Pixmap, path: &Path, tint: Rgba) -> bool {
    let (ox, oy) = ORIGIN.with(|o| *o.borrow());
    let drew = BACKDROP.with(|cell| {
        let cell = cell.borrow();
        let Some(b) = cell.as_ref() else {
            return false;
        };
        // Picture pixel → screen → surface.
        let t = Transform::from_row(b.k, 0.0, 0.0, b.k, b.left - ox, b.top - oy);
        let shader = Pattern::new(
            b.img.as_ref(),
            SpreadMode::Pad,
            FilterQuality::Bilinear,
            1.0,
            t,
        );
        let p = Paint {
            shader,
            anti_alias: true,
            ..Paint::default()
        };
        pm.fill_path(path, &p, FillRule::Winding, Transform::identity(), None);
        true
    });
    if drew {
        pm.fill_path(
            path,
            &paint(tint),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    drew
}

/// A pane of glass: rounded `b` (logical box, scaled by `s`) with a soft shadow, the blurred
/// backdrop, `tint` and a hairline rim. Falls back to a solid `tint` at full strength when there
/// is no backdrop.
pub fn glass(pm: &mut Pixmap, b: Box2, radius: f32, tint: Rgba, s: f32) {
    let (x, y, w, h, r) = (b.x * s, b.y * s, b.w * s, b.h * s, radius * s);
    for i in 1..=3 {
        let g = i as f32 * 1.5 * s;
        if let Some(p) = rounded(x - g, y - g + 2.0 * s, w + 2.0 * g, h + 2.0 * g, r + g) {
            pm.fill_path(
                &p,
                &paint((0, 0, 0, 10)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    let Some(p) = rounded(x, y, w, h, r) else {
        return;
    };
    if !fill_glass(pm, &p, tint) {
        let solid = (tint.0, tint.1, tint.2, 240);
        pm.fill_path(
            &p,
            &paint(solid),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    rim(pm, &p, s);
}

/// The hairline light edge macOS draws around glass.
pub fn rim(pm: &mut Pixmap, p: &Path, s: f32) {
    pm.stroke_path(
        p,
        &paint((255, 255, 255, 40)),
        &stroke(s.max(1.0) * 0.8),
        Transform::identity(),
        None,
    );
}

/// One pass of a box blur of `radius`, horizontal then vertical, on straight RGBA.
fn box_blur(data: &mut [u8], w: usize, h: usize, radius: usize) {
    let mut tmp = vec![0u8; data.len()];
    blur_line(data, &mut tmp, w, h, radius, true);
    blur_line(&tmp, data, w, h, radius, false);
}

fn blur_line(src: &[u8], dst: &mut [u8], w: usize, h: usize, r: usize, horizontal: bool) {
    let (lines, len) = if horizontal { (h, w) } else { (w, h) };
    let idx = |line: usize, i: usize| {
        if horizontal {
            (line * w + i) * 4
        } else {
            (i * w + line) * 4
        }
    };
    let win = (2 * r + 1) as u32;
    for line in 0..lines {
        let mut sum = [0u32; 3];
        // Window centred on 0, edges clamped.
        for j in 0..=(2 * r) {
            let i = (j as isize - r as isize).clamp(0, len as isize - 1) as usize;
            let p = idx(line, i);
            for c in 0..3 {
                sum[c] += src[p + c] as u32;
            }
        }
        for i in 0..len {
            let p = idx(line, i);
            for c in 0..3 {
                dst[p + c] = (sum[c] / win) as u8;
            }
            dst[p + 3] = src[p + 3];
            let out = (i as isize - r as isize).clamp(0, len as isize - 1) as usize;
            let inn = (i + r + 1).min(len - 1);
            let (po, pi) = (idx(line, out), idx(line, inn));
            for c in 0..3 {
                sum[c] = sum[c] + src[pi + c] as u32 - src[po + c] as u32;
            }
        }
    }
}

/// Push colours away from grey by `amount` (1.0 leaves them), as macOS's vibrancy does to what
/// shows through its glass.
fn saturate(data: &mut [u8], amount: f32) {
    for px in data.chunks_exact_mut(4) {
        let (r, g, b) = (px[0] as f32, px[1] as f32, px[2] as f32);
        let l = 0.2126 * r + 0.7152 * g + 0.0722 * b;
        for (c, v) in [r, g, b].into_iter().enumerate() {
            px[c] = (l + (v - l) * amount).clamp(0.0, 255.0) as u8;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blur_spreads_a_sharp_edge_and_keeps_flat_areas() {
        // Left half black, right half white.
        let (w, h) = (40usize, 4usize);
        let mut d = vec![0u8; w * h * 4];
        for y in 0..h {
            for x in w / 2..w {
                let i = (y * w + x) * 4;
                d[i..i + 4].copy_from_slice(&[255, 255, 255, 255]);
            }
        }
        box_blur(&mut d, w, h, 3);
        let at = |x: usize| d[x * 4];
        assert_eq!(at(0), 0);
        assert_eq!(at(w - 1), 255);
        // The edge is now a ramp.
        assert!(
            at(w / 2 - 1) > 60 && at(w / 2 - 1) < 200,
            "{}",
            at(w / 2 - 1)
        );
        assert!(at(w / 2 - 3) < at(w / 2 - 1) && at(w / 2 - 1) < at(w / 2 + 1));
    }

    #[test]
    fn saturation_leaves_grey_and_strengthens_colour() {
        let mut d = vec![128, 128, 128, 255, 200, 100, 100, 255];
        saturate(&mut d, 1.5);
        assert_eq!(&d[0..3], &[128, 128, 128]);
        assert!(d[4] > 200 && d[5] < 100);
    }

    #[test]
    fn glass_shows_the_backdrop_through_a_tint_and_falls_back_without_one() {
        // A red screen.
        let (w, h) = (16u32, 16u32);
        let shot: Vec<u8> = (0..w * h).flat_map(|_| [220, 30, 30, 255]).collect();
        let mut pm = Pixmap::new(64, 64).unwrap();
        set_backdrop(None);
        glass(
            &mut pm,
            Box2::new(8.0, 8.0, 48.0, 48.0),
            10.0,
            TINT_DARK,
            1.0,
        );
        let solid = pm.pixel(32, 32).unwrap();
        assert!(solid.red() < 60, "solid fallback is the dark tint");

        set_backdrop(Backdrop::from_capture(&shot, w, h, 0, 0, 64));
        set_surface_origin(0, 0);
        let mut pm = Pixmap::new(64, 64).unwrap();
        glass(
            &mut pm,
            Box2::new(8.0, 8.0, 48.0, 48.0),
            10.0,
            TINT_DARK,
            1.0,
        );
        let c = pm.pixel(32, 32).unwrap().demultiply();
        assert!(
            c.red() > 100 && c.red() > c.green() * 2,
            "red shows through: {c:?}"
        );
        assert_eq!(
            pm.pixel(0, 0).unwrap().alpha(),
            0,
            "outside the pane stays clear"
        );
        set_backdrop(None);
    }
}
