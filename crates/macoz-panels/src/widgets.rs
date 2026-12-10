//! Drawing the widgets and reading what they show. The layout, packing and edit-mode hit tests
//! are in `macoz_core::widgets`; this file only paints and fetches.

use std::path::{Path, PathBuf};

use macoz_core::menubar::{
    month_grid, month_title, weekday_headings, Battery as PcBattery, LocalTime,
};
use macoz_core::panels::{Box2, NowPlaying};
use macoz_core::text::Fonts;
use macoz_core::weather::{degrees, Condition, Weather};
use macoz_core::widgets::{
    add_chips, photo_candidates, photo_index, Placed, Size, WidgetKind, WidgetLayout, BADGE,
};
use tiny_skia::{FillRule, FilterQuality, Pattern, Pixmap, SpreadMode, Transform};

use macoz_ui::*;

/// What the Weather widget has to show.
#[derive(Clone, Debug, Default)]
pub enum WeatherState {
    /// The user has not turned it on.
    #[default]
    Off,
    Loading,
    /// Turned on but no forecast: offline, or no location.
    Unavailable,
    Ready(Weather),
}

/// A picture, already scaled down and premultiplied.
pub struct Photo {
    pub pixmap: Pixmap,
}

/// Everything the widgets draw that is not in the layout.
#[derive(Default)]
pub struct WidgetData {
    pub laptop: Option<PcBattery>,
    pub peripherals: Vec<(String, Option<u8>)>,
    pub weather: WeatherState,
    pub photo: Option<Photo>,
    /// The Photos widget found no picture to show.
    pub photos_empty: bool,
    pub now_playing: Option<NowPlaying>,
}

/// Longest edge of a picture kept in memory. The widget is at most 356 × 308 logical pixels.
const PHOTO_EDGE: u32 = 720;
/// Seconds each picture stays.
pub const PHOTO_PERIOD: u64 = 30;

/// The folder the Photos widget reads: the chosen one, else `%USERPROFILE%\Pictures`.
pub fn photos_folder(chosen: &str) -> PathBuf {
    if !chosen.trim().is_empty() {
        return PathBuf::from(chosen);
    }
    std::env::var_os("USERPROFILE")
        .map(|p| Path::new(&p).join("Pictures"))
        .unwrap_or_default()
}

/// Pick the picture for `seconds` (Unix time) from `folder` and decode it. `Ok(None)` is an empty
/// folder; an unreadable picture is an error, so the caller can skip it.
pub fn load_photo(folder: &Path, seconds: u64) -> std::io::Result<Option<Photo>> {
    let names: Vec<String> = std::fs::read_dir(folder)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .filter_map(|e| e.file_name().into_string().ok())
        .collect();
    let names = photo_candidates(&names);
    let Some(mut at) = photo_index(names.len(), seconds, PHOTO_PERIOD) else {
        return Ok(None);
    };
    // A broken file is skipped rather than shown as an error, up to one lap.
    for _ in 0..names.len() {
        let name = &names[at];
        if let Some(pixmap) = decode_photo(&folder.join(name)) {
            return Ok(Some(Photo { pixmap }));
        }
        at = (at + 1) % names.len();
    }
    Ok(None)
}

fn decode_photo(path: &Path) -> Option<Pixmap> {
    let lower = path.extension()?.to_string_lossy().to_ascii_lowercase();
    let (w, h, rgba) = if lower == "png" {
        decode_png(path)?
    } else {
        decode_jpeg(path)?
    };
    scale_down(w, h, &rgba)
}

fn decode_png(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Indexed => return None, // `normalize_to_color8` expands these; defensive
    };
    Some((info.width, info.height, rgba))
}

fn decode_jpeg(path: &Path) -> Option<(u32, u32, Vec<u8>)> {
    let mut decoder =
        jpeg_decoder::Decoder::new(std::io::BufReader::new(std::fs::File::open(path).ok()?));
    decoder.read_info().ok()?;
    // Decode at a fraction of the size when the picture is big (DCT scaling): a 12-megapixel
    // photo never exists in memory at full size.
    decoder.scale(PHOTO_EDGE as u16, PHOTO_EDGE as u16).ok()?;
    let pixels = decoder.decode().ok()?;
    let info = decoder.info()?;
    let rgba: Vec<u8> = match info.pixel_format {
        jpeg_decoder::PixelFormat::RGB24 => pixels
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        jpeg_decoder::PixelFormat::L8 => pixels.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        _ => return None,
    };
    Some((u32::from(info.width), u32::from(info.height), rgba))
}

/// Box-filter `rgba` down so its longest edge is at most `PHOTO_EDGE`, premultiplied.
fn scale_down(w: u32, h: u32, rgba: &[u8]) -> Option<Pixmap> {
    if w == 0 || h == 0 || rgba.len() < (w * h * 4) as usize {
        return None;
    }
    let factor = (w.max(h) as f32 / PHOTO_EDGE as f32).max(1.0);
    let (nw, nh) = (
        ((w as f32 / factor) as u32).max(1),
        ((h as f32 / factor) as u32).max(1),
    );
    let mut pm = Pixmap::new(nw, nh)?;
    let out = pm.data_mut();
    for y in 0..nh {
        let (y0, y1) = (
            (y as f32 * factor) as u32,
            (((y + 1) as f32 * factor) as u32).clamp(1, h),
        );
        for x in 0..nw {
            let (x0, x1) = (
                (x as f32 * factor) as u32,
                (((x + 1) as f32 * factor) as u32).clamp(1, w),
            );
            let mut sum = [0u32; 4];
            let mut n = 0;
            for yy in y0..y1.max(y0 + 1).min(h) {
                for xx in x0..x1.max(x0 + 1).min(w) {
                    let i = ((yy * w + xx) * 4) as usize;
                    for c in 0..4 {
                        sum[c] += u32::from(rgba[i + c]);
                    }
                    n += 1;
                }
            }
            let n = n.max(1);
            let a = sum[3] / n;
            let o = ((y * nw + x) * 4) as usize;
            // Premultiply for tiny-skia.
            for c in 0..3 {
                out[o + c] = (sum[c] / n * a / 255) as u8;
            }
            out[o + 3] = a as u8;
        }
    }
    Some(pm)
}

// ---------------------------------------------------------------------------------------------

/// What `draw_widgets` needs besides the pixmap.
pub struct Scene<'a> {
    pub layout: &'a WidgetLayout,
    pub placed: &'a [Placed],
    pub data: &'a WidgetData,
    pub now: LocalTime,
    pub first_weekday: u8,
    pub editing: bool,
    /// While dragging in Edit mode: the widget being dragged and the one it would swap with.
    pub dragging: Option<(usize, Option<usize>)>,
    /// Canvas top-left in the pixmap's logical coordinates, and the scale.
    pub origin: (f32, f32),
    pub scale: f32,
    pub size_px: f32,
    /// The add chips (Edit mode), relative to the canvas.
    pub chips: &'a [(WidgetKind, Box2)],
}

impl Scene<'_> {
    /// Titles move right in Edit mode, out from under the remove badge.
    fn edit_inset(&self) -> f32 {
        if self.editing {
            22.0
        } else {
            0.0
        }
    }
}

pub fn draw_widgets(pm: &mut Pixmap, fonts: &mut Fonts, sc: &Scene) {
    let s = sc.scale;
    for p in sc.placed {
        let Some(spec) = sc.layout.widgets.get(p.index) else {
            continue;
        };
        let b = Box2::new(
            p.bounds.x + sc.origin.0,
            p.bounds.y + sc.origin.1,
            p.bounds.w,
            p.bounds.h,
        );
        let lifted = sc.dragging.is_some_and(|(from, _)| from == p.index);
        // Each kind of widget has its own card, as on macOS: blue glass for the battery, dark
        // for the calendar, slate for the weather, navy behind the clock face, white for the
        // digital clock, and the photo itself edge to edge.
        let tint: Option<Rgba> = match spec.kind {
            WidgetKind::Battery => Some((28, 74, 128, 170)),
            WidgetKind::Calendar => Some((36, 36, 38, 228)),
            WidgetKind::Weather => Some((44, 54, 70, 222)),
            WidgetKind::AnalogClock => Some((24, 52, 92, 168)),
            WidgetKind::FlipClock => Some((246, 246, 248, 252)),
            WidgetKind::NowPlaying => Some((36, 36, 38, 228)),
            WidgetKind::Photos => sc.data.photo.is_none().then_some((36, 36, 38, 228)),
        };
        if let Some(mut tint) = tint {
            if lifted {
                tint.3 /= 2;
            }
            card(pm, b, tint, s);
        }
        if sc.dragging.is_some_and(|(_, to)| to == Some(p.index)) {
            fill_round(pm, b, 18.0, (10, 132, 255, 70), s);
        }
        match spec.kind {
            WidgetKind::Calendar => calendar(pm, fonts, b, spec.size, sc),
            WidgetKind::AnalogClock => analog_clock(pm, fonts, b, spec.size, sc),
            WidgetKind::FlipClock => flip_clock(pm, fonts, b, sc),
            WidgetKind::Battery => battery(pm, fonts, b, spec.size, sc),
            WidgetKind::Weather => weather(pm, fonts, b, spec.size, sc),
            WidgetKind::Photos => photos(pm, fonts, b, sc),
            WidgetKind::NowPlaying => now_playing(pm, fonts, b, spec.size, sc),
        }
        if sc.editing {
            edit_badges(pm, fonts, b, spec.size.letter(), sc);
        }
    }
    if sc.editing {
        for (kind, c) in sc.chips {
            let cb = Box2::new(c.x + sc.origin.0, c.y + sc.origin.1, c.w, c.h);
            if macoz_ui::glass::has_backdrop() {
                macoz_ui::glass::glass(pm, cb, 14.0, macoz_ui::glass::TINT_CARD, s);
            } else {
                fill_round(pm, cb, 14.0, TILE_OFF, s);
            }
            fill_circle(
                pm,
                (cb.x + 14.0) * s,
                (cb.y + cb.h / 2.0) * s,
                7.0 * s,
                TILE_ON,
            );
            line(
                pm,
                &[
                    ((cb.x + 10.5) * s, (cb.y + cb.h / 2.0) * s),
                    ((cb.x + 17.5) * s, (cb.y + cb.h / 2.0) * s),
                ],
                INK,
                1.4 * s,
            );
            line(
                pm,
                &[
                    ((cb.x + 14.0) * s, (cb.y + cb.h / 2.0 - 3.5) * s),
                    ((cb.x + 14.0) * s, (cb.y + cb.h / 2.0 + 3.5) * s),
                ],
                INK,
                1.4 * s,
            );
            text(
                pm,
                fonts,
                kind.title(),
                (cb.x + 26.0) * s,
                (cb.y + cb.h / 2.0) * s,
                sc.size_px * 0.9,
                230,
                (cb.w - 30.0) * s,
            );
        }
    }
}

fn edit_badges(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, letter: &str, sc: &Scene) {
    let s = sc.scale;
    // Remove (top-left).
    let (cx, cy) = ((b.x + 4.0 + BADGE / 2.0) * s, (b.y + 4.0 + BADGE / 2.0) * s);
    fill_circle(pm, cx, cy, 9.0 * s, (70, 70, 74, 255));
    line(pm, &[(cx - 4.0 * s, cy), (cx + 4.0 * s, cy)], INK, 1.6 * s);
    // Size (top-right).
    let (sx, sy) = (
        (b.x + b.w - 4.0 - BADGE / 2.0) * s,
        (b.y + 4.0 + BADGE / 2.0) * s,
    );
    fill_circle(pm, sx, sy, 9.0 * s, TILE_ON);
    let w = fonts.measure(letter, sc.size_px * 0.82);
    text(
        pm,
        fonts,
        letter,
        sx - w / 2.0,
        sy,
        sc.size_px * 0.82,
        255,
        20.0 * s,
    );
}

fn title(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, label: &str, sc: &Scene) {
    let s = sc.scale;
    text(
        pm,
        fonts,
        label,
        (b.x + 14.0 + sc.edit_inset()) * s,
        (b.y + 16.0) * s,
        sc.size_px * 0.8,
        140,
        (b.w - 28.0) * s,
    );
}

#[allow(clippy::too_many_arguments)] // a drawing primitive
fn centred(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    label: &str,
    cx: f32,
    cy: f32,
    size_px: f32,
    alpha: u8,
    max_w: f32,
) {
    let w = fonts.measure(label, size_px).min(max_w);
    text(pm, fonts, label, cx - w / 2.0, cy, size_px, alpha, max_w);
}

// --- Shared look -----------------------------------------------------------------------------

/// Corner radius of a widget, as on macOS.
pub const WIDGET_RADIUS: f32 = 22.0;

/// A widget's card: glass tinted `tint` (or solid where there is no backdrop), with a faint
/// darkening towards the bottom for depth.
fn card(pm: &mut Pixmap, b: Box2, tint: Rgba, s: f32) {
    macoz_ui::glass::glass(pm, b, WIDGET_RADIUS, tint, s);
    if let Some(p) = rounded(b.x * s, b.y * s, b.w * s, b.h * s, WIDGET_RADIUS * s) {
        let shader = tiny_skia::LinearGradient::new(
            tiny_skia::Point::from_xy(0.0, b.y * s),
            tiny_skia::Point::from_xy(0.0, (b.y + b.h) * s),
            vec![
                tiny_skia::GradientStop::new(0.0, tiny_skia::Color::from_rgba8(255, 255, 255, 10)),
                tiny_skia::GradientStop::new(1.0, tiny_skia::Color::from_rgba8(0, 0, 0, 36)),
            ],
            SpreadMode::Pad,
            Transform::identity(),
        );
        if let Some(shader) = shader {
            let p2 = tiny_skia::Paint {
                shader,
                anti_alias: true,
                ..tiny_skia::Paint::default()
            };
            pm.fill_path(&p, &p2, FillRule::Winding, Transform::identity(), None);
        }
    }
}

/// Text in `c`, made heavier by drawing it twice a hair apart (the system font has one weight).
#[allow(clippy::too_many_arguments)]
fn bold(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    t: &str,
    x: f32,
    cy: f32,
    px: f32,
    c: Rgba,
    max_w: f32,
) {
    text_rgb(pm, fonts, t, x, cy, px, c, max_w);
    text_rgb(pm, fonts, t, x + px * 0.04, cy, px, c, max_w);
}

/// [`bold`], centred on `cx`.
#[allow(clippy::too_many_arguments)]
fn bold_centred(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    t: &str,
    cx: f32,
    cy: f32,
    px: f32,
    c: Rgba,
    max_w: f32,
) {
    let w = fonts.measure(t, px).min(max_w);
    bold(pm, fonts, t, cx - w / 2.0, cy, px, c, max_w);
}

const WHITE: Rgba = (255, 255, 255, 255);
const SOFT: Rgba = (255, 255, 255, 150);
const WEEKEND: Rgba = (142, 142, 147, 255);
const MAC_RED: Rgba = (255, 69, 58, 255);
const RAIN_BLUE: Rgba = (100, 210, 255, 255);

/// How much bigger than a small widget (about 171 × 150) this box is.
fn zoom(b: Box2) -> f32 {
    (b.w / 171.0).min(b.h / 150.0).max(0.6)
}

// --- Calendar --------------------------------------------------------------------------------

fn calendar(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, _size: Size, sc: &Scene) {
    let s = sc.scale;
    let t = sc.now;
    let z = zoom(b);
    let pad = 13.0 * z;
    // DECEMBER, in red capitals.
    let month = month_title(t.year, t.month)
        .split(' ')
        .next()
        .unwrap_or_default()
        .to_uppercase();
    bold(
        pm,
        fonts,
        &month,
        (b.x + pad + sc.edit_inset()) * s,
        (b.y + 17.0 * z) * s,
        11.5 * z * s,
        MAC_RED,
        (b.w - 2.0 * pad) * s,
    );
    let grid = month_grid(t.year, t.month, sc.first_weekday);
    let weeks = grid
        .iter()
        .filter(|w| w.iter().any(|d| d.is_some()))
        .count()
        .max(4);
    let top = b.y + 36.0 * z;
    let row_h = ((b.y + b.h - 10.0 * z - top) / (weeks as f32 + 1.0)).min(22.0 * z);
    let col_w = (b.w - 2.0 * pad + 6.0 * z) / 7.0;
    let left = b.x + pad - 3.0 * z;
    let px = 11.0 * z * s;
    let weekend = |c: usize| matches!((sc.first_weekday as usize + c) % 7, 0 | 6);
    for (i, h) in weekday_headings(sc.first_weekday).iter().enumerate() {
        bold_centred(
            pm,
            fonts,
            h,
            (left + col_w * (i as f32 + 0.5)) * s,
            (top + row_h / 2.0) * s,
            px,
            if weekend(i) { WEEKEND } else { WHITE },
            col_w * s,
        );
    }
    for (r, week) in grid.iter().take(weeks).enumerate() {
        for (c, day) in week.iter().enumerate() {
            let Some(day) = day else { continue };
            let cx = (left + col_w * (c as f32 + 0.5)) * s;
            let cy = (top + row_h * (r as f32 + 1.5)) * s;
            let today = *day == t.day;
            if today {
                fill_circle(
                    pm,
                    cx,
                    cy,
                    (row_h * 0.5).min(col_w * 0.5) * s * 0.98,
                    MAC_RED,
                );
            }
            bold_centred(
                pm,
                fonts,
                &day.to_string(),
                cx,
                cy,
                px,
                if today || !weekend(c) { WHITE } else { WEEKEND },
                col_w * s,
            );
        }
    }
}

// --- Clocks ----------------------------------------------------------------------------------

/// A white clock face with numerals, minute ticks, black hands and an orange second hand.
fn analog_face(pm: &mut Pixmap, fonts: &mut Fonts, cx: f32, cy: f32, r: f32, t: LocalTime, s: f32) {
    fill_circle(pm, cx, cy, r, WHITE);
    let ink: Rgba = (20, 20, 22, 255);
    for i in 0..60 {
        let a = (i as f32 * 6.0).to_radians();
        let hour = i % 5 == 0;
        let (r0, r1) = (r * if hour { 0.86 } else { 0.9 }, r * 0.95);
        line(
            pm,
            &[
                (cx + r0 * a.sin(), cy - r0 * a.cos()),
                (cx + r1 * a.sin(), cy - r1 * a.cos()),
            ],
            if hour { ink } else { (20, 20, 22, 120) },
            (if hour { 1.6 } else { 0.9 }) * s,
        );
    }
    for n in 1..=12 {
        let a = (n as f32 * 30.0).to_radians();
        let rr = r * 0.7;
        bold_centred(
            pm,
            fonts,
            &n.to_string(),
            cx + rr * a.sin(),
            cy - rr * a.cos(),
            r * 0.24,
            ink,
            r,
        );
    }
    let minutes = f32::from(t.minute) + f32::from(t.second) / 60.0;
    let hours = f32::from(t.hour % 12) + minutes / 60.0;
    let hand = |pm: &mut Pixmap, turns: f32, len: f32, tail: f32, w: f32, c: Rgba| {
        let a = (turns * 360.0).to_radians();
        line(
            pm,
            &[
                (cx - r * tail * a.sin(), cy + r * tail * a.cos()),
                (cx + r * len * a.sin(), cy - r * len * a.cos()),
            ],
            c,
            w,
        );
    };
    hand(pm, hours / 12.0, 0.5, 0.0, r * 0.075, ink);
    hand(pm, minutes / 60.0, 0.8, 0.0, r * 0.055, ink);
    fill_circle(pm, cx, cy, r * 0.06, ink);
    let orange: Rgba = (255, 149, 0, 255);
    hand(pm, f32::from(t.second) / 60.0, 0.86, 0.16, r * 0.02, orange);
    fill_circle(pm, cx, cy, r * 0.035, orange);
}

fn analog_clock(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    let r = (b.h / 2.0 - 11.0).min(b.w / 2.0 - 11.0);
    if size == Size::Small {
        analog_face(
            pm,
            fonts,
            (b.x + b.w / 2.0) * s,
            (b.y + b.h / 2.0) * s,
            r * s,
            sc.now,
            s,
        );
        return;
    }
    analog_face(
        pm,
        fonts,
        (b.x + 12.0 + r) * s,
        (b.y + b.h / 2.0) * s,
        r * s,
        sc.now,
        s,
    );
    let x = (b.x + 12.0 + 2.0 * r + 18.0) * s;
    let t = sc.now;
    let (h12, suffix) = if macoz_winapi::clock_power::uses_24h() {
        (u32::from(t.hour), "")
    } else {
        (
            if t.hour % 12 == 0 {
                12
            } else {
                u32::from(t.hour % 12)
            },
            if t.hour < 12 { " AM" } else { " PM" },
        )
    };
    let max_w = b.x * s + (b.w - 14.0) * s - x;
    bold(
        pm,
        fonts,
        &format!("{h12}:{:02}{suffix}", t.minute),
        x,
        (b.y + b.h / 2.0 - 10.0) * s,
        30.0 * s,
        WHITE,
        max_w,
    );
    text_rgb(
        pm,
        fonts,
        &format!(
            "{} {}",
            [
                "Sunday",
                "Monday",
                "Tuesday",
                "Wednesday",
                "Thursday",
                "Friday",
                "Saturday"
            ][usize::from(t.weekday % 7)],
            t.day
        ),
        x,
        (b.y + b.h / 2.0 + 18.0) * s,
        13.0 * s,
        SOFT,
        max_w,
    );
}

/// The point where a ray from the centre of `b` at angle `a` (0 = up, clockwise) meets `b`.
fn ray_to_edge(b: (f32, f32, f32, f32), a: f32) -> (f32, f32) {
    let (x, y, w, h) = b;
    let (cx, cy) = (x + w / 2.0, y + h / 2.0);
    let (dx, dy) = (a.sin(), -a.cos());
    let tx = if dx.abs() > 1e-6 {
        (w / 2.0) / dx.abs()
    } else {
        f32::MAX
    };
    let ty = if dy.abs() > 1e-6 {
        (h / 2.0) / dy.abs()
    } else {
        f32::MAX
    };
    let t = tx.min(ty);
    (cx + dx * t, cy + dy * t)
}

/// The digital clock: a white card, a ring of minute ticks along its edge (the passed minutes
/// darker) and the time in big heavy digits.
fn flip_clock(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, sc: &Scene) {
    let s = sc.scale;
    let t = sc.now;
    let hour = if sc.layout.settings.flip_24h {
        u32::from(t.hour)
    } else if t.hour % 12 == 0 {
        12
    } else {
        u32::from(t.hour % 12)
    };
    let inset = 9.0;
    let edge = (
        (b.x + inset) * s,
        (b.y + inset) * s,
        (b.w - 2.0 * inset) * s,
        (b.h - 2.0 * inset) * s,
    );
    let inner = (
        edge.0 + 9.0 * s,
        edge.1 + 9.0 * s,
        edge.2 - 18.0 * s,
        edge.3 - 18.0 * s,
    );
    for i in 0..60 {
        let a = (i as f32 * 6.0).to_radians();
        let major = i % 5 == 0;
        let (x1, y1) = ray_to_edge(edge, a);
        let (x0, y0) = ray_to_edge(
            if major {
                inner
            } else {
                (
                    inner.0 + 3.0 * s,
                    inner.1 + 3.0 * s,
                    inner.2 - 6.0 * s,
                    inner.3 - 6.0 * s,
                )
            },
            a,
        );
        let passed = i <= usize::from(t.second);
        line(
            pm,
            &[(x0, y0), (x1, y1)],
            if passed {
                (28, 28, 30, 255)
            } else {
                (28, 28, 30, 70)
            },
            (if major { 1.8 } else { 1.1 }) * s,
        );
    }
    let label = format!("{hour:02}:{:02}", t.minute);
    let max_w = (b.w - 34.0) * s;
    let mut px = (b.h * 0.5) * s;
    let w = fonts.measure(&label, px);
    if w > max_w {
        px *= max_w / w;
    }
    let ink = (24, 24, 26, 255);
    let w = fonts.measure(&label, px);
    let x = (b.x + b.w / 2.0) * s - w / 2.0;
    let cy = (b.y + b.h / 2.0 + 3.0) * s;
    for k in 0..3 {
        text_rgb(
            pm,
            fonts,
            &label,
            x + k as f32 * px * 0.025,
            cy,
            px,
            ink,
            max_w + px,
        );
    }
}

// --- Batteries -------------------------------------------------------------------------------

/// A laptop drawn in lines, centred on (`cx`, `cy`), `w` wide.
fn laptop_glyph(pm: &mut Pixmap, cx: f32, cy: f32, w: f32, c: Rgba, s: f32) {
    let h = w * 0.62;
    if let Some(p) = rounded(cx - w * 0.38, cy - h * 0.55, w * 0.76, h * 0.8, w * 0.06) {
        pm.stroke_path(&p, &paint(c), &stroke(1.8 * s), Transform::identity(), None);
    }
    line(
        pm,
        &[(cx - w * 0.5, cy + h * 0.33), (cx + w * 0.5, cy + h * 0.33)],
        c,
        2.2 * s,
    );
}

/// A battery ring: a track, the charge in green (red when low), a device glyph inside and a
/// small bolt on top while charging.
fn battery_ring(
    pm: &mut Pixmap,
    cx: f32,
    cy: f32,
    r: f32,
    percent: Option<u8>,
    charging: bool,
    s: f32,
) {
    let w = r * 0.24;
    arc(pm, cx, cy, r, 0.0, 359.9, (255, 255, 255, 46), w);
    if let Some(p) = percent {
        let c = if charging || p > 20 {
            (48, 209, 88, 255)
        } else {
            MAC_RED
        };
        arc(
            pm,
            cx,
            cy,
            r,
            90.0,
            90.0 - 359.9 * f32::from(p.min(100)) / 100.0,
            c,
            w,
        );
    }
    laptop_glyph(pm, cx, cy, r * 0.95, WHITE, s);
    if charging {
        let (bx, by, k) = (cx, cy - r, r * 0.22);
        line(
            pm,
            &[
                (bx + k * 0.3, by - k),
                (bx - k * 0.4, by + k * 0.1),
                (bx + k * 0.4, by - k * 0.1),
                (bx - k * 0.3, by + k),
            ],
            (48, 209, 88, 255),
            1.8 * s,
        );
    }
}

fn battery(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    let mut items: Vec<(String, Option<u8>, bool)> = Vec::new();
    if let Some(l) = sc.data.laptop {
        items.push(("This PC".into(), l.percent, l.charging));
    }
    for (name, level) in &sc.data.peripherals {
        items.push((name.clone(), *level, false));
    }
    if size == Size::Small || items.len() <= 1 {
        // One big ring and the percentage underneath, as macOS shows its own battery.
        let (pct, charging) = items.first().map_or((None, false), |i| (i.1, i.2));
        let r = 30.0;
        battery_ring(
            pm,
            (b.x + 14.0 + r + sc.edit_inset()) * s,
            (b.y + 14.0 + r) * s,
            r * s,
            pct,
            charging,
            s,
        );
        if let Some(p) = pct {
            text_rgb(
                pm,
                fonts,
                &format!("{p}%"),
                (b.x + 12.0) * s,
                (b.y + b.h - 34.0) * s,
                44.0 * s,
                WHITE,
                (b.w - 20.0) * s,
            );
        }
        if items.is_empty() {
            text_rgb(
                pm,
                fonts,
                "No battery",
                (b.x + 14.0) * s,
                (b.y + b.h - 30.0) * s,
                17.0 * s,
                SOFT,
                (b.w - 28.0) * s,
            );
        }
        return;
    }
    let per_row = if size == Size::Large {
        4
    } else {
        items.len().min(4)
    };
    let rows = if size == Size::Large { 2 } else { 1 };
    let row_h = (b.h - 16.0) / rows as f32;
    let col = (b.w - 16.0) / per_row as f32;
    let r = (col / 2.0 - 12.0).min(row_h / 2.0 - 18.0).min(30.0);
    for (i, (name, level, charging)) in items.iter().take(per_row * rows).enumerate() {
        let (c, row) = (i % per_row, i / per_row);
        let cx = b.x + 8.0 + col * (c as f32 + 0.5);
        let cy = b.y + 8.0 + row_h * row as f32 + row_h / 2.0 - 10.0;
        battery_ring(pm, cx * s, cy * s, r * s, *level, *charging, s);
        let label = level.map_or_else(|| name.clone(), |p| format!("{p}%"));
        bold_centred(
            pm,
            fonts,
            &label,
            cx * s,
            (cy + r + 16.0) * s,
            13.0 * s,
            WHITE,
            col * s,
        );
    }
}

// --- Weather ---------------------------------------------------------------------------------

fn cloud(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, c: Rgba) {
    fill_circle(pm, cx - r * 0.35, cy + r * 0.05, r * 0.42, c);
    fill_circle(pm, cx + r * 0.15, cy - r * 0.2, r * 0.5, c);
    fill_circle(pm, cx + r * 0.5, cy + r * 0.12, r * 0.36, c);
    if let Some(p) = rounded(cx - r * 0.75, cy + r * 0.05, r * 1.5, r * 0.45, r * 0.22) {
        pm.fill_path(
            &p,
            &paint(c),
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

pub fn glyph_condition(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, cond: Condition) {
    let grey: Rgba = (200, 205, 215, 255);
    match cond {
        Condition::Clear => glyph_sun(pm, cx, cy, r, (255, 204, 0, 255)),
        Condition::PartlyCloudy => {
            glyph_sun(pm, cx - r * 0.3, cy - r * 0.3, r * 0.75, (255, 204, 0, 255));
            cloud(pm, cx + r * 0.1, cy + r * 0.2, r * 0.8, grey);
        }
        Condition::Cloudy => cloud(pm, cx, cy, r, grey),
        Condition::Fog => {
            for i in 0..3 {
                let y = cy - r * 0.45 + i as f32 * r * 0.45;
                line(pm, &[(cx - r * 0.8, y), (cx + r * 0.8, y)], grey, r * 0.16);
            }
        }
        Condition::Drizzle | Condition::Rain | Condition::Thunder => {
            cloud(pm, cx, cy - r * 0.2, r * 0.9, (150, 160, 175, 255));
            let drops = if cond == Condition::Drizzle { 2 } else { 3 };
            for i in 0..drops {
                let x = cx - r * 0.4 + i as f32 * r * 0.4;
                line(
                    pm,
                    &[(x, cy + r * 0.45), (x - r * 0.1, cy + r * 0.8)],
                    (90, 170, 255, 255),
                    r * 0.13,
                );
            }
            if cond == Condition::Thunder {
                line(
                    pm,
                    &[
                        (cx + r * 0.1, cy + r * 0.3),
                        (cx - r * 0.1, cy + r * 0.6),
                        (cx + r * 0.1, cy + r * 0.6),
                        (cx - r * 0.1, cy + r * 0.9),
                    ],
                    (255, 204, 0, 255),
                    r * 0.14,
                );
            }
        }
        Condition::Snow => {
            cloud(pm, cx, cy - r * 0.2, r * 0.9, (150, 160, 175, 255));
            for i in 0..3 {
                fill_circle(
                    pm,
                    cx - r * 0.4 + i as f32 * r * 0.4,
                    cy + r * 0.6,
                    r * 0.09,
                    INK,
                );
            }
        }
    }
}

fn weather(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    let pad = 14.0;
    let place = if sc.layout.settings.weather_place.trim().is_empty() {
        "My Location".to_string()
    } else {
        sc.layout.settings.weather_place.trim().to_string()
    };
    let x = b.x + pad + sc.edit_inset();
    match &sc.data.weather {
        WeatherState::Ready(w) => {
            let left_w = if size == Size::Small {
                b.w - 2.0 * pad
            } else {
                b.w * 0.42 - pad
            };
            bold(
                pm,
                fonts,
                &place,
                x * s,
                (b.y + 20.0) * s,
                14.0 * s,
                WHITE,
                left_w * s,
            );
            text_rgb(
                pm,
                fonts,
                &degrees(w.temperature),
                x * s,
                (b.y + 56.0) * s,
                44.0 * s,
                WHITE,
                left_w * s,
            );
            // What tomorrow brings, under a small glyph, as macOS words it.
            let (glyph, words) = match w.daily.get(1) {
                Some(d) => (
                    d.condition,
                    format!(
                        "{} tomorrow",
                        w.daily.get(1).map_or("", |d| d.condition.label())
                    ),
                ),
                None => (w.condition, w.condition.label().to_string()),
            };
            glyph_condition(pm, (x + 9.0) * s, (b.y + b.h - 50.0) * s, 9.0 * s, glyph);
            bold(
                pm,
                fonts,
                &words,
                x * s,
                (b.y + b.h - 26.0) * s,
                12.5 * s,
                WHITE,
                left_w * s,
            );
            if let (Size::Small, Some(today)) = (size, w.daily.first()) {
                text_rgb(
                    pm,
                    fonts,
                    &format!("H:{} L:{}", degrees(today.high), degrees(today.low)),
                    x * s,
                    (b.y + b.h - 10.0) * s,
                    11.5 * s,
                    SOFT,
                    left_w * s,
                );
            }
            if size == Size::Small {
                return;
            }
            // The next days: name, glyph, chance of rain, low, high.
            let left = b.x + b.w * 0.5;
            let right = b.x + b.w - pad;
            let rows = if size == Size::Large { 8 } else { 5 };
            let days: Vec<_> = w.daily.iter().take(rows).collect();
            let row_h = (b.h - 2.0 * pad) / rows as f32;
            for (i, d) in days.iter().enumerate() {
                let cy = (b.y + pad + row_h * (i as f32 + 0.5)) * s;
                bold(
                    pm,
                    fonts,
                    macoz_core::weather::weekday_short(d.weekday),
                    left * s,
                    cy,
                    13.0 * s,
                    WHITE,
                    44.0 * s,
                );
                glyph_condition(pm, (left + 56.0) * s, cy, 9.0 * s, d.condition);
                if let Some(p) = d.precipitation.filter(|p| *p >= 20) {
                    bold(
                        pm,
                        fonts,
                        &format!("{p}%"),
                        (left + 70.0) * s,
                        cy,
                        12.0 * s,
                        RAIN_BLUE,
                        44.0 * s,
                    );
                }
                let hi = degrees(d.high);
                let lo = degrees(d.low);
                let hw = fonts.measure(&hi, 13.0 * s);
                bold(
                    pm,
                    fonts,
                    &hi,
                    right * s - hw,
                    cy,
                    13.0 * s,
                    WHITE,
                    40.0 * s,
                );
                let lw = fonts.measure(&lo, 13.0 * s);
                bold(
                    pm,
                    fonts,
                    &lo,
                    right * s - 38.0 * s - lw,
                    cy,
                    13.0 * s,
                    SOFT,
                    40.0 * s,
                );
            }
        }
        WeatherState::Off => {
            bold(
                pm,
                fonts,
                "Weather",
                x * s,
                (b.y + 20.0) * s,
                14.0 * s,
                WHITE,
                (b.w - 2.0 * pad) * s,
            );
            let lines = [
                "Turning it on sends your",
                "approximate location to",
                "open-meteo.com.",
            ];
            for (i, l) in lines.iter().enumerate() {
                text_rgb(
                    pm,
                    fonts,
                    l,
                    (b.x + pad) * s,
                    (b.y + 46.0 + i as f32 * 16.0) * s,
                    12.0 * s,
                    SOFT,
                    (b.w - 2.0 * pad) * s,
                );
            }
            let pill = Box2::new(b.x + pad, b.y + b.h - 36.0, 82.0, 26.0);
            fill_round(pm, pill, 13.0, TILE_ON, s);
            centred(
                pm,
                fonts,
                "Turn on",
                (pill.x + pill.w / 2.0) * s,
                (pill.y + pill.h / 2.0) * s,
                sc.size_px * 0.88,
                255,
                pill.w * s,
            );
        }
        WeatherState::Loading => {
            bold(
                pm,
                fonts,
                &place,
                x * s,
                (b.y + 20.0) * s,
                14.0 * s,
                WHITE,
                (b.w - 2.0 * pad) * s,
            );
            text_rgb(
                pm,
                fonts,
                "Loading\u{2026}",
                x * s,
                (b.y + b.h / 2.0) * s,
                13.0 * s,
                SOFT,
                (b.w - 2.0 * pad) * s,
            );
        }
        WeatherState::Unavailable => {
            bold(
                pm,
                fonts,
                &place,
                x * s,
                (b.y + 20.0) * s,
                14.0 * s,
                WHITE,
                (b.w - 2.0 * pad) * s,
            );
            for (i, l) in ["No forecast. Check your", "connection and location."]
                .iter()
                .enumerate()
            {
                text_rgb(
                    pm,
                    fonts,
                    l,
                    x * s,
                    (b.y + 50.0 + i as f32 * 16.0) * s,
                    12.0 * s,
                    SOFT,
                    (b.w - 2.0 * pad) * s,
                );
            }
        }
    }
}

// --- Photos ----------------------------------------------------------------------------------

fn photos(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, sc: &Scene) {
    let s = sc.scale;
    let Some(photo) = &sc.data.photo else {
        title(pm, fonts, b, "Photos", sc);
        let msg = if sc.data.photos_empty {
            "No pictures in the Pictures folder."
        } else {
            "Loading\u{2026}"
        };
        text(
            pm,
            fonts,
            msg,
            (b.x + 14.0) * s,
            (b.y + b.h / 2.0) * s,
            sc.size_px * 0.9,
            160,
            (b.w - 28.0) * s,
        );
        return;
    };
    // Cover-fit: scale to fill, centred, clipped to the card's rounded shape.
    let (pw, ph) = (photo.pixmap.width() as f32, photo.pixmap.height() as f32);
    let k = ((b.w * s) / pw).max((b.h * s) / ph);
    let (ox, oy) = (
        b.x * s + (b.w * s - pw * k) / 2.0,
        b.y * s + (b.h * s - ph * k) / 2.0,
    );
    let pattern = Pattern::new(
        photo.pixmap.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Bilinear,
        1.0,
        Transform::from_translate(ox, oy).pre_scale(k, k),
    );
    let paint = tiny_skia::Paint {
        shader: pattern,
        anti_alias: true,
        ..tiny_skia::Paint::default()
    };
    if let Some(path) = rounded(b.x * s, b.y * s, b.w * s, b.h * s, WIDGET_RADIUS * s) {
        pm.fill_path(
            &path,
            &paint,
            FillRule::Winding,
            Transform::identity(),
            None,
        );
    }
}

// --- Now Playing -----------------------------------------------------------------------------

fn now_playing(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    let pad = 14.0;
    title(pm, fonts, b, "Now Playing", sc);
    let Some(np) = &sc.data.now_playing else {
        text(
            pm,
            fonts,
            "Nothing playing",
            (b.x + pad) * s,
            (b.y + b.h / 2.0) * s,
            sc.size_px * 0.95,
            150,
            (b.w - 2.0 * pad) * s,
        );
        return;
    };
    let max_w = (b.w - 2.0 * pad) * s;
    text(
        pm,
        fonts,
        &np.title,
        (b.x + pad) * s,
        (b.y + 50.0) * s,
        sc.size_px * 1.1,
        255,
        max_w,
    );
    text(
        pm,
        fonts,
        &np.artist,
        (b.x + pad) * s,
        (b.y + 72.0) * s,
        sc.size_px * 0.9,
        170,
        max_w,
    );
    let kind = if np.playing {
        Transport::Pause
    } else {
        Transport::Play
    };
    let (cx, cy) = if size == Size::Small {
        (b.x + b.w / 2.0, b.y + b.h - 28.0)
    } else {
        (b.x + b.w / 2.0, b.y + b.h - 34.0)
    };
    glyph_transport(
        pm,
        (cx - 40.0) * s,
        cy * s,
        11.0 * s,
        Transport::Previous,
        INK,
    );
    glyph_transport(pm, cx * s, cy * s, 14.0 * s, kind, INK);
    glyph_transport(pm, (cx + 40.0) * s, cy * s, 11.0 * s, Transport::Next, INK);
}

/// Which part of a Now Playing widget a press at `(x, y)` (relative to the widget) is on.
pub fn now_playing_button(
    w: f32,
    h: f32,
    size: Size,
    x: f32,
    y: f32,
) -> Option<macoz_winapi::controls::Transport> {
    use macoz_winapi::controls::Transport as T;
    let cy = if size == Size::Small {
        h - 28.0
    } else {
        h - 34.0
    };
    if (y - cy).abs() > 18.0 {
        return None;
    }
    let cx = w / 2.0;
    if (x - (cx - 40.0)).abs() < 18.0 {
        Some(T::Previous)
    } else if (x - (cx + 40.0)).abs() < 18.0 {
        Some(T::Next)
    } else if (x - cx).abs() < 20.0 {
        Some(T::PlayPause)
    } else {
        None
    }
}

/// Where the "add" chips go for the layout (relative to the canvas), and the canvas's bottom
/// edge including them.
pub fn chips_for(
    layout: &WidgetLayout,
    canvas_height: f32,
    width: f32,
) -> (Vec<(WidgetKind, Box2)>, f32) {
    add_chips(&layout.available(), canvas_height + 12.0, width)
}
