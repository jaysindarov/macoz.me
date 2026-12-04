//! Drawing the dock with `tiny-skia` (`knowledge.md` #24): the only place that knows about
//! pixels. Everything it draws comes from `macoz_core::dock`'s layout, so what is drawn and
//! what is hit-tested can never disagree.

use std::collections::HashMap;

use macoz_core::dock::{label_box, ItemKey, Layout, Metrics};
use macoz_core::CachedIcon;
use tiny_skia::{
    Color, FillRule, FilterQuality, IntSize, Paint, Path, PathBuilder, Pixmap, PixmapPaint, Stroke,
    Transform,
};

/// Colours from `design/tokens.json` → `color.dark`, as straight RGBA.
mod palette {
    pub const SLAB: (u8, u8, u8, u8) = (28, 28, 30, 214);
    pub const SLAB_BORDER: (u8, u8, u8, u8) = (255, 255, 255, 40);
    pub const SEPARATOR: (u8, u8, u8, u8) = (255, 255, 255, 64);
    pub const INDICATOR: (u8, u8, u8, u8) = (255, 255, 255, 204);
    pub const PLACEHOLDER: (u8, u8, u8, u8) = (120, 120, 128, 255);
    pub const SHADOW: (u8, u8, u8, u8) = (0, 0, 0, 18);
    pub const LABEL: (u8, u8, u8, u8) = (44, 44, 46, 242);
}

/// `radius.dock` from the design tokens.
const SLAB_RADIUS: f32 = 20.0;

fn paint(rgba: (u8, u8, u8, u8)) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(rgba.0, rgba.1, rgba.2, rgba.3));
    p.anti_alias = true;
    p
}

fn rounded_rect(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<Path> {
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

/// The Launchpad icon: a rounded tile with a grid of coloured dots, drawn here because Windows
/// has no icon for it.
pub fn launchpad_icon(px: u32) -> Option<Pixmap> {
    use tiny_skia::{FillRule, Paint, PathBuilder, Transform};
    let mut pm = Pixmap::new(px, px)?;
    let s = px as f32;
    let mut tile = PathBuilder::new();
    let r = s * 0.22;
    tile.move_to(r, 0.0);
    tile.line_to(s - r, 0.0);
    tile.quad_to(s, 0.0, s, r);
    tile.line_to(s, s - r);
    tile.quad_to(s, s, s - r, s);
    tile.line_to(r, s);
    tile.quad_to(0.0, s, 0.0, s - r);
    tile.line_to(0.0, r);
    tile.quad_to(0.0, 0.0, r, 0.0);
    tile.close();
    let tile = tile.finish()?;
    let mut paint = Paint::default();
    paint.set_color_rgba8(58, 62, 78, 255);
    paint.anti_alias = true;
    pm.fill_path(
        &tile,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    let colours = [
        (255, 95, 87),
        (255, 189, 46),
        (40, 200, 64),
        (10, 132, 255),
        (191, 90, 242),
        (255, 95, 87),
        (255, 159, 10),
        (100, 210, 255),
        (40, 200, 64),
    ];
    for (i, (r8, g8, b8)) in colours.iter().enumerate() {
        let (col, row) = ((i % 3) as f32, (i / 3) as f32);
        let (cx, cy) = (s * (0.25 + col * 0.25), s * (0.25 + row * 0.25));
        if let Some(dot) = PathBuilder::from_circle(cx, cy, s * 0.085) {
            paint.set_color_rgba8(*r8, *g8, *b8, 255);
            pm.fill_path(&dot, &paint, FillRule::Winding, Transform::identity(), None);
        }
    }
    Some(pm)
}

/// Straight RGBA (what the icon cache holds) to a premultiplied pixmap.
pub fn icon_pixmap(icon: &CachedIcon) -> Option<Pixmap> {
    let mut data = icon.rgba.clone();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        for c in &mut px[..3] {
            *c = ((*c as u32 * a + 127) / 255) as u8;
        }
    }
    Pixmap::from_vec(data, IntSize::from_wh(icon.width, icon.height)?)
}

/// Everything one frame needs.
pub struct Frame<'a> {
    pub width: u32,
    pub height: u32,
    pub scale: f32,
    pub metrics: &'a Metrics,
    pub layout: &'a Layout,
    pub keys: &'a [ItemKey],
    pub running: &'a [bool],
    pub icons: &'a HashMap<ItemKey, Pixmap>,
    /// The hovered item and its rendered name (white, premultiplied).
    pub label: Option<(usize, &'a Pixmap)>,
    /// Launch bounce: how far each icon is lifted, in logical pixels.
    pub offsets: &'a [f32],
    /// Notification badge text per item (already rendered), drawn at the icon's top-right.
    pub badges: &'a [Option<Pixmap>],
    /// An auto-hidden dock: only the top rows of the window are on screen, so paint them
    /// almost transparent. A fully transparent pixel lets the pointer through; this one
    /// catches it, which is how the dock learns the pointer reached the screen edge.
    pub edge_strip: bool,
    /// A visible auto-hide dock: make the gap under the slab catch the pointer too, so a
    /// pointer resting on the very bottom edge still counts as on the dock and it stays up.
    pub margin_catch: bool,
}

/// Draw a frame and return it as **premultiplied BGRA**, ready for the layered window.
pub fn draw(frame: &Frame, out: &mut Vec<u8>) -> Option<()> {
    let mut pixmap = Pixmap::new(frame.width, frame.height)?;
    let s = frame.scale;
    let m = frame.metrics;
    let center = frame.width as f32 / 2.0;

    // The slab: anchored to the bottom, fixed height, width follows the animated layout.
    let slab_h = m.slab_height() * s;
    let slab_w = frame.layout.slab_width * s;
    let slab_x = center - slab_w / 2.0;
    let slab_y = frame.height as f32 - m.edge_margin * s - slab_h;

    // A soft shadow from a few widening, faint copies: tiny-skia has no blur.
    for i in 1..=4 {
        let grow = i as f32 * 2.0 * s;
        if let Some(path) = rounded_rect(
            slab_x - grow,
            slab_y - grow + 2.0 * s,
            slab_w + 2.0 * grow,
            slab_h + 2.0 * grow,
            SLAB_RADIUS * s + grow,
        ) {
            pixmap.fill_path(
                &path,
                &paint(palette::SHADOW),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }

    let slab = rounded_rect(slab_x, slab_y, slab_w, slab_h, SLAB_RADIUS * s)?;
    pixmap.fill_path(
        &slab,
        &paint(palette::SLAB),
        FillRule::Winding,
        Transform::identity(),
        None,
    );
    let stroke = Stroke {
        width: s.max(1.0),
        ..Stroke::default()
    };
    pixmap.stroke_path(
        &slab,
        &paint(palette::SLAB_BORDER),
        &stroke,
        Transform::identity(),
        None,
    );

    // Icons sit on a common baseline and grow upwards out of the slab, as on macOS.
    let icon_baseline = slab_y + (m.padding + m.icon_size) * s;
    let indicator_y = icon_baseline + (m.indicator_gap + m.indicator_size / 2.0) * s;

    for &sep in &frame.layout.separators_x {
        let x = center + sep * s;
        if let Some(rect) = tiny_skia::Rect::from_xywh(
            x - m.separator_width * s / 2.0,
            slab_y + m.padding * s,
            (m.separator_width * s).max(1.0),
            m.icon_size * s,
        ) {
            pixmap.fill_rect(
                rect,
                &paint(palette::SEPARATOR),
                Transform::identity(),
                None,
            );
        }
    }

    for (i, slot) in frame.layout.slots.iter().enumerate() {
        let size = slot.size * s;
        let x = center + slot.center_x * s - size / 2.0;
        let y = icon_baseline - size - frame.offsets.get(i).copied().unwrap_or(0.0) * s;

        match frame.keys.get(i).and_then(|k| frame.icons.get(k)) {
            Some(icon) => {
                let sx = size / icon.width() as f32;
                let sy = size / icon.height() as f32;
                let paint = PixmapPaint {
                    quality: FilterQuality::Bicubic,
                    ..PixmapPaint::default()
                };
                pixmap.draw_pixmap(
                    0,
                    0,
                    icon.as_ref(),
                    &paint,
                    Transform::from_row(sx, 0.0, 0.0, sy, x, y),
                    None,
                );
            }
            None => {
                if let Some(path) = rounded_rect(x, y, size, size, size * 0.22) {
                    pixmap.fill_path(
                        &path,
                        &paint(palette::PLACEHOLDER),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
        }

        if let Some(Some(text)) = frame.badges.get(i) {
            let r = (9.0 * s).max(text.width() as f32 / 2.0 + 4.0 * s);
            let (bx, by) = (x + size - 3.0 * s, y + 5.0 * s);
            if let Some(path) = PathBuilder::from_circle(bx, by, r) {
                pixmap.fill_path(
                    &path,
                    &paint((255, 59, 48, 255)),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            pixmap.draw_pixmap(
                (bx - text.width() as f32 / 2.0).round() as i32,
                (by - text.height() as f32 / 2.0).round() as i32,
                text.as_ref(),
                &PixmapPaint::default(),
                Transform::identity(),
                None,
            );
        }

        if frame.running.get(i).copied().unwrap_or(false) {
            if let Some(dot) = PathBuilder::from_circle(
                center + slot.center_x * s,
                indicator_y,
                m.indicator_size * s / 2.0,
            ) {
                pixmap.fill_path(
                    &dot,
                    &paint(palette::INDICATOR),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        }
    }

    if let Some((index, text)) = frame.label {
        if let Some(slot) = frame.layout.slots.get(index) {
            draw_label(&mut pixmap, frame, slot, icon_baseline, center, text);
        }
    }

    if frame.margin_catch {
        if let Some(rect) = tiny_skia::Rect::from_xywh(
            slab_x,
            frame.height as f32 - m.edge_margin * s,
            slab_w,
            m.edge_margin * s,
        ) {
            pixmap.fill_rect(rect, &paint((0, 0, 0, 1)), Transform::identity(), None);
        }
    }
    if frame.edge_strip {
        let rows = (macoz_core::dock::AUTOHIDE_STRIP_PX as f32 * s).ceil();
        // The middle half of the screen: a catch zone, not a barrier across the whole edge.
        let (x0, w) = (frame.width as f32 * 0.25, frame.width as f32 * 0.5);
        if let Some(rect) = tiny_skia::Rect::from_xywh(x0, 0.0, w, rows) {
            pixmap.fill_rect(rect, &paint((0, 0, 0, 1)), Transform::identity(), None);
        }
    }

    // tiny-skia stores premultiplied RGBA; UpdateLayeredWindow wants premultiplied BGRA.
    out.clear();
    out.extend_from_slice(pixmap.data());
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(())
}

/// The name pill above the hovered icon. Placement is `macoz_core::dock::label_box`, in
/// logical pixels; text lands on whole pixels so it stays crisp.
fn draw_label(
    pixmap: &mut Pixmap,
    frame: &Frame,
    slot: &macoz_core::dock::Slot,
    icon_baseline: f32,
    center: f32,
    text: &Pixmap,
) {
    let s = frame.scale;
    let m = frame.metrics;
    let icon_top = (icon_baseline - slot.size * s) / s;
    let b = label_box(
        slot,
        icon_top,
        text.width() as f32 / s,
        frame.width as f32 / 2.0 / s,
        m,
    );
    let (x, y, w, h) = (
        (center + b.left * s).round(),
        (b.top * s).round(),
        (b.width * s).round(),
        (b.height * s).round(),
    );
    if let Some(pill) = rounded_rect(x, y, w, h, m.label_radius * s) {
        pixmap.fill_path(
            &pill,
            &paint(palette::LABEL),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        let stroke = Stroke {
            width: s.max(1.0),
            ..Stroke::default()
        };
        pixmap.stroke_path(
            &pill,
            &paint(palette::SLAB_BORDER),
            &stroke,
            Transform::identity(),
            None,
        );
    }
    let tx = (x + (w - text.width() as f32) / 2.0).round() as i32;
    let ty = (y + (h - text.height() as f32) / 2.0).round() as i32;
    pixmap.draw_pixmap(
        tx,
        ty,
        text.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}
