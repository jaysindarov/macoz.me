//! Drawing primitives shared by the panels and Spotlight: colours, text, rounded shapes, icon glyphs.

#![forbid(unsafe_code)]

pub mod glass;

use macoz_core::panels::Box2;
use macoz_core::text::Fonts;
use tiny_skia::{
    Color, FillRule, IntSize, LineCap, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke,
    Transform,
};

pub type Rgba = (u8, u8, u8, u8);

pub const PANEL: Rgba = (30, 30, 34, 244);
pub const EDGE: Rgba = (255, 255, 255, 36);
pub const TILE_OFF: Rgba = (255, 255, 255, 24);
pub const TILE_ON: Rgba = (10, 132, 255, 255);
pub const INK: Rgba = (255, 255, 255, 255);
pub const TRACK: Rgba = (255, 255, 255, 40);

pub fn paint(c: Rgba) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c.0, c.1, c.2, c.3));
    p.anti_alias = true;
    p
}

pub fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    }
}

pub fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
    let r = r.min(w / 2.0).min(h / 2.0).max(0.0);
    let mut pb = PathBuilder::new();
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

pub fn fill_round(pm: &mut Pixmap, b: Box2, r: f32, c: Rgba, s: f32) {
    if let Some(p) = rounded(b.x * s, b.y * s, b.w * s, b.h * s, r * s) {
        pm.fill_path(
            &p,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn fill_circle(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r) {
        pm.fill_path(
            &p,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn polyline(points: &[(f32, f32)]) -> Option<Path> {
    let mut pb = PathBuilder::new();
    for (i, &(x, y)) in points.iter().enumerate() {
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.finish()
}

pub fn line(pm: &mut Pixmap, pts: &[(f32, f32)], c: Rgba, w: f32) {
    if let Some(p) = polyline(pts) {
        pm.stroke_path(&p, &paint(c), &stroke(w), Transform::identity(), None);
    }
}

/// An arc of the circle at (`cx`, `cy`); angles in degrees, 0 = right, 90 = up.
#[allow(clippy::too_many_arguments)] // a drawing primitive: target, circle, span, colour, width
pub fn arc(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, from: f32, to: f32, c: Rgba, w: f32) {
    let steps = 20;
    let pts: Vec<(f32, f32)> = (0..=steps)
        .map(|i| {
            let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
            (cx + r * a.cos(), cy - r * a.sin())
        })
        .collect();
    line(pm, &pts, c, w);
}

/// Text as a white, premultiplied pixmap.
pub fn text_pixmap(fonts: &mut Fonts, text: &str, size_px: f32) -> Option<Pixmap> {
    let mask = fonts.render(text, size_px)?;
    let data = mask.alpha.iter().flat_map(|&a| [a, a, a, a]).collect();
    Pixmap::from_vec(data, IntSize::from_wh(mask.width, mask.height)?)
}

/// Draw `text` with its left edge at `x` and vertical centre at `cy` (physical pixels). `alpha`
/// scales the white. Text is shortened with an ellipsis to fit `max_w`.
#[allow(clippy::too_many_arguments)] // a drawing primitive: target, font, string, position, size, alpha, width
pub fn text(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    text: &str,
    x: f32,
    cy: f32,
    size_px: f32,
    alpha: u8,
    max_w: f32,
) {
    let fitted = fonts.fit(text, size_px, max_w);
    let Some(mut t) = text_pixmap(fonts, &fitted, size_px) else {
        return;
    };
    if alpha < 255 {
        for px in t.data_mut() {
            *px = (*px as u32 * alpha as u32 / 255) as u8;
        }
    }
    pm.draw_pixmap(
        x.round() as i32,
        (cy - t.height() as f32 / 2.0).round() as i32,
        t.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

/// [`text`] with a soft dark shadow under it, for labels that sit on bare glass or desktop.
#[allow(clippy::too_many_arguments)]
pub fn text_on_glass(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    s: &str,
    x: f32,
    cy: f32,
    size_px: f32,
    alpha: u8,
    max_w: f32,
) {
    let d = (size_px / 14.0).max(1.0);
    text_rgb(pm, fonts, s, x, cy + d, size_px, (0, 0, 0, 110), max_w);
    text(pm, fonts, s, x, cy, size_px, alpha, max_w);
}

/// The panel body with a soft shadow, filling `body` (physical pixels).
pub fn panel_body(pm: &mut Pixmap, body: Box2, radius: f32, s: f32) {
    for i in 1..=5 {
        let grow = i as f32 * 2.0 * s;
        if let Some(p) = rounded(
            body.x - grow,
            body.y - grow + 3.0 * s,
            body.w + 2.0 * grow,
            body.h + 2.0 * grow,
            radius * s + grow,
        ) {
            pm.fill_path(
                &p,
                &paint((0, 0, 0, 14)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    if let Some(p) = rounded(body.x, body.y, body.w, body.h, radius * s) {
        // Frosted glass when the surface installed a backdrop (`glass`), solid otherwise.
        if !glass::fill_glass(pm, &p, glass::TINT_DARK) {
            pm.fill_path(
                &p,
                &paint(PANEL),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
        pm.stroke_path(
            &p,
            &paint(EDGE),
            &stroke(s.max(1.0)),
            Transform::identity(),
            None,
        );
    }
}

// --- glyphs: all drawn centred on (cx, cy) within about `r` pixels ---------------------------

pub fn glyph_wifi(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    let (bx, by) = (cx, cy + r * 0.55);
    fill_circle(pm, bx, by, r * 0.12, c);
    for k in [0.4_f32, 0.72, 1.0] {
        arc(pm, bx, by, r * k * 1.25, 42.0, 138.0, c, r * 0.16);
    }
}

pub fn glyph_bluetooth(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    let p = |x: f32, y: f32| (cx + (x - 0.5) * r * 1.2, cy + (y - 0.5) * r * 1.9);
    line(
        pm,
        &[
            p(0.1, 0.3),
            p(0.9, 0.72),
            p(0.5, 0.97),
            p(0.5, 0.03),
            p(0.9, 0.28),
            p(0.1, 0.7),
        ],
        c,
        r * 0.16,
    );
}

pub fn glyph_moon(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    let size = (r * 2.0).ceil().max(2.0) as u32;
    let Some(mut layer) = Pixmap::new(size, size) else {
        return;
    };
    fill_circle(&mut layer, r, r, r * 0.9, c);
    let mut clear = paint(c);
    clear.blend_mode = tiny_skia::BlendMode::Clear;
    if let Some(cut) = PathBuilder::from_circle(r + r * 0.45, r - r * 0.35, r * 0.78) {
        layer.fill_path(&cut, &clear, FillRule::Winding, Transform::identity(), None);
    }
    pm.draw_pixmap(
        (cx - r).round() as i32,
        (cy - r).round() as i32,
        layer.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

/// A circle with its right half filled: light and dark.
pub fn glyph_appearance(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    if let Some(p) = PathBuilder::from_circle(cx, cy, r * 0.85) {
        pm.stroke_path(
            &p,
            &paint(c),
            &stroke(r * 0.16),
            Transform::identity(),
            None,
        );
    }
    let mut pb = PathBuilder::new();
    pb.move_to(cx, cy - r * 0.85);
    for i in 0..=16 {
        let a = (-90.0 + 180.0 * i as f32 / 16.0).to_radians();
        pb.line_to(cx + r * 0.85 * a.cos(), cy + r * 0.85 * a.sin());
    }
    pb.close();
    if let Some(half) = pb.finish() {
        pm.fill_path(
            &half,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn glyph_speaker(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, waves: u8, muted: bool, c: Rgba) {
    let mut pb = PathBuilder::new();
    let (x0, u) = (cx - r * 0.9, r * 0.5);
    pb.move_to(x0, cy - u * 0.55);
    pb.line_to(x0 + u * 0.7, cy - u * 0.55);
    pb.line_to(x0 + u * 1.6, cy - u * 1.25);
    pb.line_to(x0 + u * 1.6, cy + u * 1.25);
    pb.line_to(x0 + u * 0.7, cy + u * 0.55);
    pb.line_to(x0, cy + u * 0.55);
    pb.close();
    if let Some(p) = pb.finish() {
        pm.fill_path(
            &p,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if muted {
        let o = x0 + u * 2.0;
        line(
            pm,
            &[(o, cy - u * 0.8), (o + u * 1.2, cy + u * 0.8)],
            c,
            r * 0.16,
        );
        line(
            pm,
            &[(o, cy + u * 0.8), (o + u * 1.2, cy - u * 0.8)],
            c,
            r * 0.16,
        );
    } else {
        for (i, k) in [0.9_f32, 1.4, 1.9].iter().enumerate() {
            if (i as u8) < waves {
                arc(pm, x0 + u * 1.6, cy, u * k, -42.0, 42.0, c, r * 0.15);
            }
        }
    }
}

pub fn glyph_sun(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    fill_circle(pm, cx, cy, r * 0.38, c);
    for i in 0..8 {
        let a = (i as f32 * 45.0).to_radians();
        line(
            pm,
            &[
                (cx + r * 0.62 * a.cos(), cy + r * 0.62 * a.sin()),
                (cx + r * 0.95 * a.cos(), cy + r * 0.95 * a.sin()),
            ],
            c,
            r * 0.14,
        );
    }
}

pub fn glyph_chevron(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, down: bool, c: Rgba) {
    let d = if down { 1.0 } else { -1.0 };
    line(
        pm,
        &[
            (cx - r * 0.6, cy - r * 0.3 * d),
            (cx, cy + r * 0.3 * d),
            (cx + r * 0.6, cy - r * 0.3 * d),
        ],
        c,
        r * 0.2,
    );
}

pub fn glyph_transport(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, kind: Transport, c: Rgba) {
    let tri = |pm: &mut Pixmap, x: f32, right: bool, c: Rgba| {
        let d = if right { 1.0 } else { -1.0 };
        let mut pb = PathBuilder::new();
        pb.move_to(x - d * r * 0.5, cy - r * 0.6);
        pb.line_to(x + d * r * 0.5, cy);
        pb.line_to(x - d * r * 0.5, cy + r * 0.6);
        pb.close();
        if let Some(p) = pb.finish() {
            pm.fill_path(
                &p,
                &paint(c),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    };
    match kind {
        Transport::Play => tri(pm, cx, true, c),
        Transport::Pause => {
            for dx in [-0.35_f32, 0.35] {
                if let Some(p) = rounded(
                    cx + dx * r - r * 0.17,
                    cy - r * 0.6,
                    r * 0.34,
                    r * 1.2,
                    r * 0.1,
                ) {
                    pm.fill_path(
                        &p,
                        &paint(c),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }
        Transport::Next => {
            tri(pm, cx - r * 0.3, true, c);
            tri(pm, cx + r * 0.3, true, c);
        }
        Transport::Previous => {
            tri(pm, cx + r * 0.3, false, c);
            tri(pm, cx - r * 0.3, false, c);
        }
    }
}

#[derive(Clone, Copy)]
pub enum Transport {
    Play,
    Pause,
    Next,
    Previous,
}

/// Like [`text`], in any colour (`rgba` is straight; its alpha scales the text).
#[allow(clippy::too_many_arguments)]
pub fn text_rgb(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    text: &str,
    x: f32,
    cy: f32,
    size_px: f32,
    rgba: Rgba,
    max_w: f32,
) {
    let fitted = fonts.fit(text, size_px, max_w);
    let Some(mask) = fonts.render(&fitted, size_px) else {
        return;
    };
    let Some(size) = IntSize::from_wh(mask.width, mask.height) else {
        return;
    };
    let data: Vec<u8> = mask
        .alpha
        .iter()
        .flat_map(|&a| {
            let a = u32::from(a) * u32::from(rgba.3) / 255;
            let c = |v: u8| (u32::from(v) * a / 255) as u8;
            [c(rgba.0), c(rgba.1), c(rgba.2), a as u8]
        })
        .collect();
    let Some(t) = Pixmap::from_vec(data, size) else {
        return;
    };
    pm.draw_pixmap(
        x.round() as i32,
        (cy - t.height() as f32 / 2.0).round() as i32,
        t.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}
