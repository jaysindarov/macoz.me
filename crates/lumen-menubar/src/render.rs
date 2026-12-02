//! Drawing the menu bar with `tiny-skia`: a flat translucent strip, text, and the battery.

use lumen_core::menubar::Metrics;
use lumen_core::text::{Fonts, TextMask};
use tiny_skia::{
    Color, FillRule, IntSize, Paint, PathBuilder, Pixmap, PixmapPaint, Rect, Stroke, Transform,
};

const BAR: (u8, u8, u8, u8) = (22, 22, 26, 190);
const BAR_EDGE: (u8, u8, u8, u8) = (255, 255, 255, 36);
const INK: (u8, u8, u8, u8) = (255, 255, 255, 255);
const INK_DIM: (u8, u8, u8, u8) = (255, 255, 255, 150);
const BOLT: (u8, u8, u8, u8) = (22, 22, 26, 255);
const LOW: (u8, u8, u8, u8) = (255, 69, 58, 255);

fn paint(c: (u8, u8, u8, u8)) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c.0, c.1, c.2, c.3));
    p.anti_alias = true;
    p
}

/// What one frame shows.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub metrics: &'a Metrics,
    pub app_name: &'a str,
    pub clock: &'a str,
    /// `(percent text, level 0–100, charging)`.
    pub battery: Option<(Option<String>, Option<u8>, bool)>,
}

/// Rendered text, white, premultiplied: coverage becomes alpha.
fn text_pixmap(fonts: &mut Fonts, text: &str, size_px: f32) -> Option<Pixmap> {
    let mask: TextMask = fonts.render(text, size_px)?;
    let data = mask.alpha.iter().flat_map(|&a| [a, a, a, a]).collect();
    Pixmap::from_vec(data, IntSize::from_wh(mask.width, mask.height)?)
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let r = r.min(w / 2.0).min(h / 2.0);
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

/// Where and how the battery glyph is drawn (physical pixels).
#[derive(Clone, Copy)]
struct BatteryGlyph {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    level: Option<u8>,
    charging: bool,
    scale: f32,
}

/// The battery glyph, top-left at (`x`, `y`).
fn draw_battery(pm: &mut Pixmap, g: &BatteryGlyph) {
    let BatteryGlyph {
        x,
        y,
        w,
        h,
        level,
        charging,
        scale: s,
    } = *g;
    let line = (1.2 * s).max(1.0);
    let nub_w = 2.0 * s;
    let body_w = w - nub_w;
    let ink = if level.is_some_and(|l| l <= 10) && !charging {
        LOW
    } else {
        INK
    };
    if let Some(body) = rounded(
        x + line / 2.0,
        y + line / 2.0,
        body_w - line,
        h - line,
        3.0 * s,
    ) {
        let stroke = Stroke {
            width: line,
            ..Stroke::default()
        };
        pm.stroke_path(&body, &paint(INK_DIM), &stroke, Transform::identity(), None);
    }
    if let Some(nub) = Rect::from_xywh(x + body_w, y + h * 0.32, nub_w * 0.8, h * 0.36) {
        pm.fill_rect(nub, &paint(INK_DIM), Transform::identity(), None);
    }
    let inner = line + 1.2 * s;
    let fill_w = (body_w - 2.0 * inner) * f32::from(level.unwrap_or(0)) / 100.0;
    if fill_w >= 1.0 {
        if let Some(fill) = rounded(x + inner, y + inner, fill_w, h - 2.0 * inner, 1.6 * s) {
            pm.fill_path(
                &fill,
                &paint(ink),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    if charging {
        // A lightning bolt over the cell, in the bar's colour so it reads on the fill.
        let (cx, cy) = (x + body_w / 2.0, y + h / 2.0);
        let u = h * 0.28;
        let mut pb = PathBuilder::new();
        pb.move_to(cx + 0.9 * u, cy - 1.6 * u);
        pb.line_to(cx - 1.1 * u, cy + 0.2 * u);
        pb.line_to(cx - 0.05 * u, cy + 0.2 * u);
        pb.line_to(cx - 0.9 * u, cy + 1.6 * u);
        pb.line_to(cx + 1.1 * u, cy - 0.2 * u);
        pb.line_to(cx + 0.05 * u, cy - 0.2 * u);
        pb.close();
        if let Some(bolt) = pb.finish() {
            let outline = Stroke {
                width: 1.0 * s,
                ..Stroke::default()
            };
            pm.stroke_path(&bolt, &paint(INK), &outline, Transform::identity(), None);
            pm.fill_path(
                &bolt,
                &paint(BOLT),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
}

/// Draw a frame; returns **premultiplied BGRA** for the layered window.
pub fn draw(frame: &Frame, fonts: &mut Fonts, out: &mut Vec<u8>) -> Option<()> {
    let mut pm = Pixmap::new(frame.width, frame.height)?;
    let s = frame.scale;
    let m = frame.metrics;
    let (w, h) = (frame.width as f32, frame.height as f32);

    if let Some(bar) = Rect::from_xywh(0.0, 0.0, w, h) {
        pm.fill_rect(bar, &paint(BAR), Transform::identity(), None);
    }
    if let Some(edge) = Rect::from_xywh(0.0, h - s.max(1.0), w, s.max(1.0)) {
        pm.fill_rect(edge, &paint(BAR_EDGE), Transform::identity(), None);
    }

    let size_px = m.font_size * s;
    let center_y = |th: f32| ((h - th) / 2.0).round();
    let blit = |pm: &mut Pixmap, text: &Pixmap, x: f32| {
        pm.draw_pixmap(
            x.round() as i32,
            center_y(text.height() as f32) as i32,
            text.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    };

    // Left: the app in front.
    if let Some(name) = text_pixmap(fonts, frame.app_name, size_px) {
        blit(&mut pm, &name, m.padding_x * s);
    }

    // Right: battery (when there is one), then the clock, packed against the edge.
    let clock = text_pixmap(fonts, frame.clock, size_px);
    let battery_text = frame
        .battery
        .as_ref()
        .and_then(|(t, _, _)| t.as_deref())
        .and_then(|t| text_pixmap(fonts, t, size_px));
    let icon_w = m.battery_width * s;
    let gap_inner = 5.0 * s;
    let mut widths = Vec::new();
    if frame.battery.is_some() {
        widths.push(
            battery_text
                .as_ref()
                .map_or(0.0, |t| t.width() as f32 + gap_inner)
                + icon_w,
        );
    }
    widths.push(clock.as_ref().map_or(0.0, |t| t.width() as f32));
    let scaled = Metrics {
        padding_x: m.padding_x * s,
        item_gap: m.item_gap * s,
        ..*m
    };
    let xs = lumen_core::menubar::right_aligned_x(&widths, w, &scaled);
    let mut next = 0;
    if let Some((_, level, charging)) = &frame.battery {
        let mut x = xs[next];
        if let Some(t) = &battery_text {
            blit(&mut pm, t, x);
            x += t.width() as f32 + gap_inner;
        }
        let bh = m.battery_height * s;
        let glyph = BatteryGlyph {
            x: x.round(),
            y: ((h - bh) / 2.0).round(),
            w: icon_w,
            h: bh,
            level: *level,
            charging: *charging,
            scale: s,
        };
        draw_battery(&mut pm, &glyph);
        next += 1;
    }
    if let Some(t) = &clock {
        blit(&mut pm, t, xs[next]);
    }

    out.clear();
    out.extend_from_slice(pm.data());
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(())
}
