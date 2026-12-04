//! Drawing the menu bar with `tiny-skia`: a flat translucent strip, text, and the battery.

use macoz_core::menubar::{
    battery_text, month_grid, month_title, sensor_color, volume_waves, weekday_headings, wifi_arcs,
    CalendarMetrics, Item, ItemKind, Metrics, Network,
};
use macoz_core::text::{Fonts, TextMask};
use tiny_skia::{
    BlendMode, Color, FillRule, IntSize, LineCap, Paint, Path, PathBuilder, Pixmap, PixmapPaint,
    Rect, Stroke, Transform,
};

const BAR: (u8, u8, u8, u8) = (22, 22, 26, 190);
const BAR_EDGE: (u8, u8, u8, u8) = (255, 255, 255, 36);
const INK: (u8, u8, u8, u8) = (255, 255, 255, 255);
const INK_DIM: (u8, u8, u8, u8) = (255, 255, 255, 150);
const BOLT: (u8, u8, u8, u8) = (22, 22, 26, 255);
const ACCENT: (u8, u8, u8, u8) = (10, 132, 255, 255);
const POPOVER: (u8, u8, u8, u8) = (30, 30, 34, 240);
const LOW: (u8, u8, u8, u8) = (255, 69, 58, 255);

fn paint(c: (u8, u8, u8, u8)) -> Paint<'static> {
    let mut p = Paint::default();
    p.set_color(Color::from_rgba8(c.0, c.1, c.2, c.3));
    p.anti_alias = true;
    p
}

/// The calendar popover to draw under the bar.
pub struct CalendarView<'a> {
    /// Left edge, physical pixels.
    pub left: f32,
    pub year: u16,
    pub month: u8,
    /// 0 = Sunday, 1 = Monday.
    pub first_weekday: u8,
    /// Today as (year, month, day), highlighted when that month is showing.
    pub today: (u16, u8, u8),
    pub metrics: &'a CalendarMetrics,
}

/// What one frame shows.
pub struct Frame<'a> {
    /// The window: the bar, plus room below it while a popover is open.
    pub width: u32,
    pub height: u32,
    pub bar_height: u32,
    pub scale: f32,
    pub metrics: &'a Metrics,
    pub app_name: &'a str,
    pub clock: &'a str,
    pub items: &'a [Item],
    pub calendar: Option<CalendarView<'a>>,
    /// A tooltip under an item: its left edge (physical px) and its lines.
    pub tip: Option<(f32, &'a [String])>,
    /// Decoded icons of the mirrored tray items, by key. A missing one gets a placeholder.
    pub tray_icons: &'a std::collections::HashMap<String, Pixmap>,
    /// An auto-hidden bar: only its bottom rows are on screen, so paint just those, almost
    /// transparent but not quite, which is what lets them catch the pointer.
    pub hidden: bool,
}

/// Where each item was drawn, for hit-testing clicks.
#[derive(Default)]
pub struct Layout {
    /// `(kind, left, right)` in physical pixels along the bar.
    pub items: Vec<(ItemKind, f32, f32)>,
    /// The app name's extent.
    pub app_name: Option<(f32, f32)>,
    /// The Macoz mark's extent, at the left end.
    pub macoz: Option<(f32, f32)>,
    /// `(registry key, left, right)` of each mirrored tray icon.
    pub tray: Vec<(String, f32, f32)>,
}

/// Gap between the bar and a popover under it, in logical pixels.
pub const POPOVER_GAP: f32 = 6.0;
/// Room for the popover's shadow below and beside it, in logical pixels.
pub const POPOVER_SHADOW: f32 = 14.0;

fn stroke(width: f32) -> Stroke {
    Stroke {
        width,
        line_cap: LineCap::Round,
        ..Stroke::default()
    }
}

/// A polyline arc of the circle at (`cx`, `cy`): angles in degrees, 0 = right, 90 = up.
fn arc(cx: f32, cy: f32, r: f32, from: f32, to: f32) -> Option<Path> {
    let steps = 18;
    let mut pb = PathBuilder::new();
    for i in 0..=steps {
        let a = (from + (to - from) * i as f32 / steps as f32).to_radians();
        let (x, y) = (cx + r * a.cos(), cy - r * a.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.finish()
}

fn polyline(points: &[(f32, f32)]) -> Option<Path> {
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

fn stroke_path(pm: &mut Pixmap, path: Option<Path>, ink: (u8, u8, u8, u8), width: f32) {
    if let Some(path) = path {
        pm.stroke_path(
            &path,
            &paint(ink),
            &stroke(width),
            Transform::identity(),
            None,
        );
    }
}

/// The Macoz mark: a four-pointed star with concave sides, a glint of light.
fn draw_mark(pm: &mut Pixmap, cx: f32, cy: f32, r: f32) {
    let inner = r * 0.36;
    let mut pb = PathBuilder::new();
    for i in 0..8 {
        let a = (i as f32) * std::f32::consts::FRAC_PI_4 - std::f32::consts::FRAC_PI_2;
        let rad = if i % 2 == 0 { r } else { inner };
        let (x, y) = (cx + rad * a.cos(), cy + rad * a.sin());
        if i == 0 {
            pb.move_to(x, y);
        } else {
            pb.line_to(x, y);
        }
    }
    pb.close();
    if let Some(star) = pb.finish() {
        pm.fill_path(
            &star,
            &paint(INK),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

/// An icon's size in logical pixels (width, height).
fn icon_size(item: &Item) -> (f32, f32) {
    match item {
        Item::Tray(_) => (16.0, 16.0),
        Item::Privacy(_) => (9.0, 9.0),
        Item::Bluetooth { .. } => (11.0, 15.0),
        Item::Volume { .. } => (18.0, 13.0),
        Item::DoNotDisturb => (12.0, 12.0),
        Item::Network(_) => (18.0, 13.0),
        Item::Spotlight => (15.0, 15.0),
        Item::ControlCenter => (16.0, 14.0),
        // Sized from their text.
        Item::Input(_) | Item::Battery(_) | Item::Clock => (0.0, 0.0),
    }
}

fn draw_network(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, n: Network, s: f32) {
    let line = 1.5 * s;
    match n {
        Network::Wired => {
            // A small monitor: it is not Wi-Fi, and says "connected".
            if let Some(body) = rounded(x + 2.0 * s, y + 1.0 * s, w - 4.0 * s, h - 5.0 * s, 1.5 * s)
            {
                pm.stroke_path(
                    &body,
                    &paint(INK),
                    &stroke(1.3 * s),
                    Transform::identity(),
                    None,
                );
            }
            stroke_path(
                pm,
                polyline(&[
                    (x + w / 2.0, y + h - 4.0 * s),
                    (x + w / 2.0, y + h - 1.0 * s),
                ]),
                INK,
                1.3 * s,
            );
            stroke_path(
                pm,
                polyline(&[
                    (x + 5.0 * s, y + h - 1.0 * s),
                    (x + w - 5.0 * s, y + h - 1.0 * s),
                ]),
                INK,
                1.3 * s,
            );
        }
        Network::Offline | Network::Wifi { .. } => {
            let lit = match n {
                Network::Wifi { bars } => wifi_arcs(bars),
                _ => 0,
            };
            let (cx, cy) = (x + w / 2.0, y + h - 1.5 * s);
            if let Some(dot) = PathBuilder::from_circle(cx, cy, 1.5 * s) {
                let ink = if matches!(n, Network::Offline) {
                    INK_DIM
                } else {
                    INK
                };
                pm.fill_path(
                    &dot,
                    &paint(ink),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
            for (i, r) in [4.5_f32, 8.0, 11.5].iter().enumerate() {
                let ink = if (i as u8) < lit { INK } else { INK_DIM };
                stroke_path(pm, arc(cx, cy, r * s, 42.0, 138.0), ink, line);
            }
            if matches!(n, Network::Offline) {
                stroke_path(
                    pm,
                    polyline(&[(x + 2.0 * s, y + h), (x + w - 2.0 * s, y)]),
                    INK,
                    line,
                );
            }
        }
    }
}

fn draw_bluetooth(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, on: bool, s: f32) {
    let p = |px: f32, py: f32| (x + px * w, y + py * h);
    let rune = polyline(&[
        p(0.12, 0.3),
        p(0.88, 0.72),
        p(0.5, 0.97),
        p(0.5, 0.03),
        p(0.88, 0.28),
        p(0.12, 0.7),
    ]);
    stroke_path(pm, rune, if on { INK } else { INK_DIM }, 1.4 * s);
}

fn draw_volume(pm: &mut Pixmap, x: f32, y: f32, h: f32, level: u8, muted: bool, s: f32) {
    let cy = y + h / 2.0;
    let mut pb = PathBuilder::new();
    pb.move_to(x, cy - 2.6 * s);
    pb.line_to(x + 3.2 * s, cy - 2.6 * s);
    pb.line_to(x + 6.8 * s, y + 0.6 * s);
    pb.line_to(x + 6.8 * s, y + h - 0.6 * s);
    pb.line_to(x + 3.2 * s, cy + 2.6 * s);
    pb.line_to(x, cy + 2.6 * s);
    pb.close();
    if let Some(speaker) = pb.finish() {
        pm.fill_path(
            &speaker,
            &paint(INK),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if muted {
        let o = x + 10.0 * s;
        stroke_path(
            pm,
            polyline(&[(o, cy - 3.0 * s), (o + 6.0 * s, cy + 3.0 * s)]),
            INK,
            1.4 * s,
        );
        stroke_path(
            pm,
            polyline(&[(o, cy + 3.0 * s), (o + 6.0 * s, cy - 3.0 * s)]),
            INK,
            1.4 * s,
        );
    } else {
        for (i, r) in [3.0_f32, 5.5, 8.0].iter().enumerate() {
            if (i as u8) < volume_waves(level, false) {
                stroke_path(pm, arc(x + 6.8 * s, cy, r * s, -42.0, 42.0), INK, 1.3 * s);
            }
        }
    }
}

fn draw_moon(pm: &mut Pixmap, x: f32, y: f32, size: f32, s: f32) {
    // A crescent: a disc with a smaller disc cut out of it, built on a scratch layer.
    let px = size.ceil() as u32;
    let Some(mut layer) = Pixmap::new(px, px) else {
        return;
    };
    let r = size / 2.0 - 0.5 * s;
    if let Some(disc) = PathBuilder::from_circle(size / 2.0, size / 2.0, r) {
        layer.fill_path(
            &disc,
            &paint(INK),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
    if let Some(cut) =
        PathBuilder::from_circle(size / 2.0 + 0.32 * size, size / 2.0 - 0.26 * size, r * 0.86)
    {
        let mut clear = paint(INK);
        clear.blend_mode = BlendMode::Clear;
        layer.fill_path(&cut, &clear, FillRule::Winding, Transform::identity(), None);
    }
    pm.draw_pixmap(
        x.round() as i32,
        y.round() as i32,
        layer.as_ref(),
        &PixmapPaint::default(),
        Transform::identity(),
        None,
    );
}

fn draw_spotlight(pm: &mut Pixmap, x: f32, y: f32, size: f32, s: f32) {
    let r = size * 0.32;
    if let Some(lens) = PathBuilder::from_circle(x + r + 0.8 * s, y + r + 0.8 * s, r) {
        pm.stroke_path(
            &lens,
            &paint(INK),
            &stroke(1.5 * s),
            Transform::identity(),
            None,
        );
    }
    let from = x + r * 1.0 + 0.8 * s + r * 0.72;
    stroke_path(
        pm,
        polyline(&[
            (from, from - x + y),
            (x + size - 0.8 * s, y + size - 0.8 * s),
        ]),
        INK,
        1.8 * s,
    );
}

fn draw_control_center(pm: &mut Pixmap, x: f32, y: f32, w: f32, h: f32, s: f32) {
    let pill_h = 6.0 * s;
    for (row, knob_right) in [(0.0_f32, true), (h - pill_h, false)] {
        if let Some(pill) = rounded(
            x + 0.6 * s,
            y + row + 0.6 * s,
            w - 1.2 * s,
            pill_h - 1.2 * s,
            pill_h / 2.0,
        ) {
            pm.stroke_path(
                &pill,
                &paint(INK),
                &stroke(1.2 * s),
                Transform::identity(),
                None,
            );
        }
        let kx = if knob_right {
            x + w - 3.6 * s
        } else {
            x + 3.6 * s
        };
        if let Some(knob) = PathBuilder::from_circle(kx, y + row + pill_h / 2.0, 1.7 * s) {
            pm.fill_path(
                &knob,
                &paint(INK),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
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

/// Draw a frame; returns **premultiplied BGRA** for the layered window and where items went.
pub fn draw(frame: &Frame, fonts: &mut Fonts, out: &mut Vec<u8>) -> Option<Layout> {
    let mut pm = Pixmap::new(frame.width, frame.height)?;
    let s = frame.scale;
    let m = frame.metrics;
    let bar_w = frame.width as f32;
    let bar_h = frame.bar_height as f32;
    let mut layout = Layout::default();
    if frame.hidden {
        if let Some(strip) = Rect::from_xywh(
            0.0,
            bar_h - (macoz_core::dock::AUTOHIDE_STRIP_PX as f32 * s).ceil(),
            bar_w,
            bar_h,
        ) {
            pm.fill_rect(strip, &paint((0, 0, 0, 1)), Transform::identity(), None);
        }
        out.clear();
        out.extend_from_slice(pm.data());
        for px in out.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        return Some(layout);
    }

    if let Some(bar) = Rect::from_xywh(0.0, 0.0, bar_w, bar_h) {
        pm.fill_rect(bar, &paint(BAR), Transform::identity(), None);
    }
    if let Some(edge) = Rect::from_xywh(0.0, bar_h - s.max(1.0), bar_w, s.max(1.0)) {
        pm.fill_rect(edge, &paint(BAR_EDGE), Transform::identity(), None);
    }

    let size_px = m.font_size * s;
    let blit = |pm: &mut Pixmap, text: &Pixmap, x: f32, cy: f32| {
        pm.draw_pixmap(
            x.round() as i32,
            (cy - text.height() as f32 / 2.0).round() as i32,
            text.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    };
    let cy = bar_h / 2.0;

    // Left: the Macoz mark, then the app in front.
    let mark = 14.0 * s;
    let mark_x = m.padding_x * s;
    draw_mark(&mut pm, mark_x + mark / 2.0, cy, mark / 2.0);
    layout.macoz = Some((mark_x, mark_x + mark));
    if let Some(name) = text_pixmap(fonts, frame.app_name, size_px) {
        let x = mark_x + mark + m.item_gap * s * 0.9;
        blit(&mut pm, &name, x, cy);
        layout.app_name = Some((x, x + name.width() as f32));
    }

    // Right: the items, packed against the edge.
    struct Laid {
        item: usize,
        text: Option<Pixmap>,
        width: f32,
    }
    let gap_inner = 5.0 * s;
    let mut laid: Vec<Laid> = Vec::new();
    for (i, item) in frame.items.iter().enumerate() {
        let (text, width) = match item {
            Item::Clock => {
                let t = text_pixmap(fonts, frame.clock, size_px);
                let w = t.as_ref().map_or(0.0, |t| t.width() as f32);
                (t, w)
            }
            Item::Battery(b) => {
                let t = battery_text(b).and_then(|t| text_pixmap(fonts, &t, size_px));
                let w =
                    t.as_ref().map_or(0.0, |t| t.width() as f32 + gap_inner) + m.battery_width * s;
                (t, w)
            }
            Item::Input(code) => {
                let t = text_pixmap(fonts, code, size_px * 0.85);
                let w = t.as_ref().map_or(0.0, |t| t.width() as f32) + 9.0 * s;
                (t, w)
            }
            other => (None, icon_size(other).0 * s),
        };
        laid.push(Laid {
            item: i,
            text,
            width,
        });
    }
    let widths: Vec<f32> = laid.iter().map(|l| l.width).collect();
    let scaled = Metrics {
        padding_x: m.padding_x * s,
        item_gap: m.item_gap * s,
        ..*m
    };
    let xs = macoz_core::menubar::right_aligned_x(&widths, bar_w, &scaled);

    for (l, &x) in laid.iter().zip(&xs) {
        let item = &frame.items[l.item];
        let (_, ih) = icon_size(item);
        let (iw, ih) = (l.width, ih * s);
        let y = (cy - ih / 2.0).round();
        match item {
            Item::Clock => {
                if let Some(t) = &l.text {
                    blit(&mut pm, t, x, cy);
                }
            }
            Item::Battery(b) => {
                let mut bx = x;
                if let Some(t) = &l.text {
                    blit(&mut pm, t, bx, cy);
                    bx += t.width() as f32 + gap_inner;
                }
                let bh = m.battery_height * s;
                let glyph = BatteryGlyph {
                    x: bx.round(),
                    y: (cy - bh / 2.0).round(),
                    w: m.battery_width * s,
                    h: bh,
                    level: b.percent,
                    charging: b.charging,
                    scale: s,
                };
                draw_battery(&mut pm, &glyph);
            }
            Item::Input(_) => {
                let bh = 14.0 * s;
                if let Some(frame_path) =
                    rounded(x + 0.6 * s, cy - bh / 2.0, iw - 1.2 * s, bh, 3.5 * s)
                {
                    pm.stroke_path(
                        &frame_path,
                        &paint(INK),
                        &stroke(1.2 * s),
                        Transform::identity(),
                        None,
                    );
                }
                if let Some(t) = &l.text {
                    blit(&mut pm, t, x + (iw - t.width() as f32) / 2.0, cy);
                }
            }
            Item::Tray(key) => {
                match frame.tray_icons.get(key) {
                    Some(icon) => {
                        let sx = iw / icon.width() as f32;
                        let sy = ih / icon.height() as f32;
                        let quality = PixmapPaint {
                            quality: tiny_skia::FilterQuality::Bicubic,
                            ..PixmapPaint::default()
                        };
                        pm.draw_pixmap(
                            0,
                            0,
                            icon.as_ref(),
                            &quality,
                            Transform::from_row(sx, 0.0, 0.0, sy, x, y),
                            None,
                        );
                    }
                    None => {
                        if let Some(sq) = rounded(x, y, iw, ih, 4.0 * s) {
                            pm.fill_path(
                                &sq,
                                &paint(INK_DIM),
                                FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                }
                layout.tray.push((key.clone(), x, x + iw));
            }
            Item::Privacy(sensor) => {
                let (r, g, b) = sensor_color(*sensor);
                if let Some(dot) = PathBuilder::from_circle(x + iw / 2.0, cy, iw / 2.0) {
                    pm.fill_path(
                        &dot,
                        &paint((r, g, b, 255)),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
            Item::Network(n) => draw_network(&mut pm, x, y, iw, ih, *n, s),
            Item::Bluetooth { on } => draw_bluetooth(&mut pm, x, y, iw, ih, *on, s),
            Item::Volume { level, muted } => draw_volume(&mut pm, x, y, ih, *level, *muted, s),
            Item::DoNotDisturb => draw_moon(&mut pm, x, y, iw, s),
            Item::Spotlight => draw_spotlight(&mut pm, x, y, iw, s),
            Item::ControlCenter => draw_control_center(&mut pm, x, y, iw, ih, s),
        }
        layout.items.push((item.kind(), x, x + iw));
    }

    if let Some((left, lines)) = frame.tip {
        draw_tip(&mut pm, fonts, left, bar_h + 4.0 * s, lines, s, size_px);
    }
    if let Some(cal) = &frame.calendar {
        draw_calendar(&mut pm, fonts, cal, bar_h + POPOVER_GAP * s, s, size_px);
    }

    out.clear();
    out.extend_from_slice(pm.data());
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    Some(layout)
}

/// Room a tooltip needs under the bar, in logical pixels: three lines, padding and shadow.
pub const TIP_ROOM: f32 = 4.0 + 3.0 * 18.0 + 16.0 + POPOVER_SHADOW;

/// A small dark label under the bar, one line of text per entry.
fn draw_tip(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    left: f32,
    top: f32,
    lines: &[String],
    s: f32,
    size_px: f32,
) {
    let rendered: Vec<Pixmap> = lines
        .iter()
        .take(3)
        .filter_map(|l| text_pixmap(fonts, l, size_px))
        .collect();
    if rendered.is_empty() {
        return;
    }
    let pad = 8.0 * s;
    let line_h = 18.0 * s;
    let w = rendered
        .iter()
        .map(|t| t.width() as f32)
        .fold(0.0, f32::max)
        + 2.0 * pad;
    let h = rendered.len() as f32 * line_h + 2.0 * pad - 2.0 * s;
    let x = left.round();
    if let Some(body) = rounded(x, top, w, h, 7.0 * s) {
        pm.fill_path(
            &body,
            &paint(POPOVER),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pm.stroke_path(
            &body,
            &paint(BAR_EDGE),
            &stroke(s.max(1.0)),
            Transform::identity(),
            None,
        );
    }
    for (i, t) in rendered.iter().enumerate() {
        pm.draw_pixmap(
            (x + pad).round() as i32,
            (top + pad - s + i as f32 * line_h + (line_h - t.height() as f32) / 2.0).round() as i32,
            t.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    }
}

/// The month popover, top-left at (`cal.left`, `top`).
fn draw_calendar(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    cal: &CalendarView,
    top: f32,
    s: f32,
    size_px: f32,
) {
    let cm = cal.metrics;
    let (w, h) = (cm.width * s, cm.height() * s);

    for i in 1..=4 {
        let grow = i as f32 * 2.0 * s;
        if let Some(shadow) = rounded(
            cal.left - grow,
            top - grow + 3.0 * s,
            w + 2.0 * grow,
            h + 2.0 * grow,
            cm.radius * s + grow,
        ) {
            pm.fill_path(
                &shadow,
                &paint((0, 0, 0, 16)),
                FillRule::Winding,
                Transform::identity(),
                None,
            );
        }
    }
    if let Some(body) = rounded(cal.left, top, w, h, cm.radius * s) {
        pm.fill_path(
            &body,
            &paint(POPOVER),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
        pm.stroke_path(
            &body,
            &paint(BAR_EDGE),
            &stroke(s.max(1.0)),
            Transform::identity(),
            None,
        );
    }

    let centered = |pm: &mut Pixmap, text: &Pixmap, cx: f32, cy: f32| {
        pm.draw_pixmap(
            (cx - text.width() as f32 / 2.0).round() as i32,
            (cy - text.height() as f32 / 2.0).round() as i32,
            text.as_ref(),
            &PixmapPaint::default(),
            Transform::identity(),
            None,
        );
    };

    // Header: previous, title, next.
    let header_cy = top + (cm.padding + cm.header_height / 2.0) * s;
    if let Some(title) = text_pixmap(fonts, &month_title(cal.year, cal.month), size_px * 1.08) {
        centered(pm, &title, cal.left + w / 2.0, header_cy);
    }
    let chev = 4.0 * s;
    let left_x = cal.left + (cm.padding + cm.header_height / 2.0) * s;
    let right_x = cal.left + w - (cm.padding + cm.header_height / 2.0) * s;
    stroke_path(
        pm,
        polyline(&[
            (left_x + chev / 2.0, header_cy - chev),
            (left_x - chev / 2.0, header_cy),
            (left_x + chev / 2.0, header_cy + chev),
        ]),
        INK,
        1.6 * s,
    );
    stroke_path(
        pm,
        polyline(&[
            (right_x - chev / 2.0, header_cy - chev),
            (right_x + chev / 2.0, header_cy),
            (right_x - chev / 2.0, header_cy + chev),
        ]),
        INK,
        1.6 * s,
    );

    // Weekday headings.
    let heading_cy = top + (cm.padding + cm.header_height + cm.weekday_height / 2.0) * s;
    for (col, label) in weekday_headings(cal.first_weekday).iter().enumerate() {
        if let Some(t) = text_pixmap(fonts, label, size_px * 0.85) {
            let cx = cal.left + (cm.padding + (col as f32 + 0.5) * cm.cell) * s;
            let mut dim = t;
            for px in dim.data_mut().chunks_exact_mut(4) {
                for c in px.iter_mut() {
                    *c = (*c as u32 * 150 / 255) as u8;
                }
            }
            centered(pm, &dim, cx, heading_cy);
        }
    }

    // Days.
    let showing_today = (cal.year, cal.month) == (cal.today.0, cal.today.1);
    for (row, week) in month_grid(cal.year, cal.month, cal.first_weekday)
        .iter()
        .enumerate()
    {
        for (col, day) in week.iter().enumerate() {
            let Some(day) = day else { continue };
            let (ox, oy) = cm.cell_origin(row, col);
            let (cx, cy) = (
                cal.left + (ox + cm.cell / 2.0) * s,
                top + (oy + cm.cell / 2.0) * s,
            );
            if showing_today && *day == cal.today.2 {
                if let Some(disc) = PathBuilder::from_circle(cx, cy, cm.cell * 0.42 * s) {
                    pm.fill_path(
                        &disc,
                        &paint(ACCENT),
                        FillRule::Winding,
                        Transform::identity(),
                        None,
                    );
                }
            }
            if let Some(t) = text_pixmap(fonts, &day.to_string(), size_px) {
                centered(pm, &t, cx, cy);
            }
        }
    }
}
