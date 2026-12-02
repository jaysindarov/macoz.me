//! Drawing the widgets and reading what they show. The layout, packing and edit-mode hit tests
//! are in `lumen_core::widgets`; this file only paints and fetches.

use std::path::{Path, PathBuf};

use lumen_core::menubar::{
    month_grid, month_title, weekday_headings, Battery as PcBattery, LocalTime,
};
use lumen_core::panels::{Box2, NowPlaying};
use lumen_core::text::Fonts;
use lumen_core::weather::{degrees, Condition, Weather};
use lumen_core::widgets::{
    add_chips, photo_candidates, photo_index, Placed, Size, WidgetKind, WidgetLayout, BADGE,
};
use tiny_skia::{FillRule, FilterQuality, Pattern, Pixmap, SpreadMode, Transform};

use crate::ui::*;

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

const CARD: Rgba = (255, 255, 255, 26);
const GREEN: Rgba = (48, 209, 88, 255);
const RED: Rgba = (255, 69, 58, 255);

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
        fill_round(
            pm,
            b,
            18.0,
            if lifted { (255, 255, 255, 12) } else { CARD },
            s,
        );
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
            fill_round(pm, cb, 14.0, TILE_OFF, s);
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

// --- Calendar --------------------------------------------------------------------------------

fn calendar(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    let t = sc.now;
    let head = if size == Size::Large { 30.0 } else { 22.0 };
    text(
        pm,
        fonts,
        &month_title(t.year, t.month),
        (b.x + 14.0 + sc.edit_inset()) * s,
        (b.y + head / 2.0 + 6.0) * s,
        sc.size_px * if size == Size::Large { 1.1 } else { 0.95 },
        255,
        (b.w - 28.0) * s,
    );
    let grid_top = b.y + head + 10.0;
    let rows = 7.0; // headings and six weeks
    let row_h = (b.y + b.h - 6.0 - grid_top) / rows;
    let col_w = (b.w - 20.0) / 7.0;
    let small = sc.size_px * if size == Size::Large { 0.92 } else { 0.76 };
    for (i, h) in weekday_headings(sc.first_weekday).iter().enumerate() {
        centred(
            pm,
            fonts,
            h,
            (b.x + 10.0 + col_w * (i as f32 + 0.5)) * s,
            (grid_top + row_h / 2.0) * s,
            small,
            120,
            col_w * s,
        );
    }
    let grid = month_grid(t.year, t.month, sc.first_weekday);
    for (r, week) in grid.iter().enumerate() {
        for (c, day) in week.iter().enumerate() {
            let Some(day) = day else { continue };
            let cx = (b.x + 10.0 + col_w * (c as f32 + 0.5)) * s;
            let cy = (grid_top + row_h * (r as f32 + 1.5)) * s;
            let today = *day == t.day;
            if today {
                fill_circle(
                    pm,
                    cx,
                    cy,
                    (row_h * 0.5).min(col_w * 0.5) * s * 0.95,
                    TILE_ON,
                );
            }
            centred(
                pm,
                fonts,
                &day.to_string(),
                cx,
                cy,
                small,
                if today { 255 } else { 215 },
                col_w * s,
            );
        }
    }
}

// --- Clocks ----------------------------------------------------------------------------------

fn analog_face(pm: &mut Pixmap, cx: f32, cy: f32, r: f32, t: LocalTime, s: f32) {
    fill_circle(pm, cx, cy, r, (255, 255, 255, 22));
    for i in 0..12 {
        let a = (i as f32 * 30.0).to_radians();
        let long = i % 3 == 0;
        let (r0, r1) = (r * if long { 0.82 } else { 0.9 }, r * 0.96);
        line(
            pm,
            &[
                (cx + r0 * a.sin(), cy - r0 * a.cos()),
                (cx + r1 * a.sin(), cy - r1 * a.cos()),
            ],
            (255, 255, 255, if long { 220 } else { 110 }),
            (if long { 1.8 } else { 1.0 }) * s,
        );
    }
    let minutes = f32::from(t.minute) + f32::from(t.second) / 60.0;
    let hours = f32::from(t.hour % 12) + minutes / 60.0;
    let hand = |pm: &mut Pixmap, turns: f32, len: f32, w: f32, c: Rgba| {
        let a = (turns * 360.0).to_radians();
        line(
            pm,
            &[(cx, cy), (cx + r * len * a.sin(), cy - r * len * a.cos())],
            c,
            w,
        );
    };
    hand(pm, hours / 12.0, 0.5, 3.4 * s, INK);
    hand(pm, minutes / 60.0, 0.78, 2.4 * s, INK);
    fill_circle(pm, cx, cy, 3.0 * s, (255, 159, 10, 255));
}

fn analog_clock(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    let r = (b.h / 2.0 - 12.0).min(b.w / 2.0 - 12.0);
    if size == Size::Small {
        analog_face(
            pm,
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
        (b.x + 14.0 + r) * s,
        (b.y + b.h / 2.0) * s,
        r * s,
        sc.now,
        s,
    );
    let x = (b.x + 14.0 + 2.0 * r + 18.0) * s;
    let t = sc.now;
    let (h12, suffix) = if lumen_winapi::clock_power::uses_24h() {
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
    text(
        pm,
        fonts,
        &format!("{h12}:{:02}{suffix}", t.minute),
        x,
        (b.y + b.h / 2.0 - 8.0) * s,
        sc.size_px * 2.0,
        255,
        b.x * s + (b.w - 14.0) * s - x,
    );
    text(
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
        sc.size_px * 0.95,
        170,
        b.x * s + (b.w - 14.0) * s - x,
    );
}

fn flip_clock(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, sc: &Scene) {
    let s = sc.scale;
    let t = sc.now;
    let (hour, suffix) = if sc.layout.settings.flip_24h {
        (u32::from(t.hour), None)
    } else {
        (
            if t.hour % 12 == 0 {
                12
            } else {
                u32::from(t.hour % 12)
            },
            Some(if t.hour < 12 { "AM" } else { "PM" }),
        )
    };
    let digits = [format!("{hour:02}"), format!("{:02}", t.minute)];
    let (cw, ch) = (112.0, 104.0);
    let gap = 14.0;
    let left = b.x + (b.w - (2.0 * cw + gap)) / 2.0;
    let top = b.y + (b.h - ch) / 2.0;
    for (i, d) in digits.iter().enumerate() {
        let card = Box2::new(left + i as f32 * (cw + gap), top, cw, ch);
        fill_round(pm, card, 12.0, (20, 20, 22, 255), s);
        centred(
            pm,
            fonts,
            d,
            (card.x + cw / 2.0) * s,
            (card.y + ch / 2.0) * s,
            sc.size_px * 5.2,
            255,
            cw * s,
        );
        // The hinge.
        line(
            pm,
            &[
                (card.x * s, (card.y + ch / 2.0) * s),
                ((card.x + cw) * s, (card.y + ch / 2.0) * s),
            ],
            (0, 0, 0, 200),
            2.0 * s,
        );
    }
    if let Some(sfx) = suffix {
        text(
            pm,
            fonts,
            sfx,
            (left + 2.0 * cw + gap - 26.0) * s,
            (top + ch + 10.0) * s,
            sc.size_px * 0.8,
            150,
            40.0 * s,
        );
    }
}

// --- Batteries -------------------------------------------------------------------------------

#[allow(clippy::too_many_arguments)] // a drawing primitive
fn ring(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    cx: f32,
    cy: f32,
    r: f32,
    percent: Option<u8>,
    charging: bool,
    label: &str,
    sc: &Scene,
) {
    let s = sc.scale;
    arc(pm, cx, cy, r, 0.0, 359.9, TRACK, 4.5 * s);
    let center = match percent {
        Some(p) => {
            let c = if charging || p > 20 { GREEN } else { RED };
            arc(
                pm,
                cx,
                cy,
                r,
                90.0,
                90.0 - 359.9 * f32::from(p.min(100)) / 100.0,
                c,
                4.5 * s,
            );
            format!("{p}")
        }
        None => "?".to_string(),
    };
    centred(
        pm,
        fonts,
        &center,
        cx,
        cy,
        sc.size_px * if r > 24.0 * s { 1.25 } else { 1.05 },
        255,
        r * 1.6,
    );
    centred(
        pm,
        fonts,
        &if percent.is_none() && !label.is_empty() {
            format!("{label} \u{b7} unknown")
        } else {
            label.to_string()
        },
        cx,
        cy + r + 12.0 * s,
        sc.size_px * 0.74,
        150,
        r * 3.4,
    );
}

fn battery(pm: &mut Pixmap, fonts: &mut Fonts, b: Box2, size: Size, sc: &Scene) {
    let s = sc.scale;
    title(pm, fonts, b, "Batteries", sc);
    let mut items: Vec<(String, Option<u8>, bool)> = Vec::new();
    if let Some(l) = sc.data.laptop {
        items.push(("This PC".into(), l.percent, l.charging));
    }
    for (name, level) in &sc.data.peripherals {
        items.push((name.clone(), *level, false));
    }
    if items.is_empty() {
        text(
            pm,
            fonts,
            "No batteries",
            (b.x + 14.0) * s,
            (b.y + b.h / 2.0) * s,
            sc.size_px * 0.95,
            150,
            (b.w - 28.0) * s,
        );
        return;
    }
    let (per_row, rows) = match size {
        Size::Small => (2, 1),
        Size::Medium => (4, 1),
        Size::Large => (4, 2),
    };
    let area_top = b.y + 30.0;
    let row_h = (b.h - 34.0) / rows as f32;
    let r = ((b.w - 20.0) / per_row as f32 / 2.0 - 8.0)
        .min(row_h / 2.0 - 14.0)
        .min(30.0);
    for (i, (name, level, charging)) in items.iter().take(per_row * rows).enumerate() {
        let (col, row) = (i % per_row, i / per_row);
        let cx = b.x + 10.0 + (b.w - 20.0) / per_row as f32 * (col as f32 + 0.5);
        let cy = area_top + row_h * row as f32 + row_h / 2.0 - 6.0;
        let short = if name.chars().count() > 12 {
            name.chars().take(11).collect::<String>() + "\u{2026}"
        } else {
            name.clone()
        };
        ring(
            pm,
            fonts,
            cx * s,
            cy * s,
            r * s,
            *level,
            *charging,
            &short,
            sc,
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
    match &sc.data.weather {
        WeatherState::Ready(w) => {
            glyph_condition(
                pm,
                (b.x + pad + 14.0) * s,
                (b.y + 30.0) * s,
                15.0 * s,
                w.condition,
            );
            text(
                pm,
                fonts,
                &degrees(w.temperature),
                (b.x + pad) * s,
                (b.y + 72.0) * s,
                sc.size_px * 2.7,
                255,
                100.0 * s,
            );
            text(
                pm,
                fonts,
                w.condition.label(),
                (b.x + pad) * s,
                (b.y + 100.0) * s,
                sc.size_px * 0.9,
                190,
                (b.w * if size == Size::Small { 1.0 } else { 0.4 } - 2.0 * pad) * s,
            );
            if size != Size::Small {
                let count = if size == Size::Large { 6 } else { 4 };
                let (left, top) = if size == Size::Large {
                    (b.x + pad, b.y + 116.0)
                } else {
                    (b.x + b.w * 0.42, b.y + 18.0)
                };
                let width = if size == Size::Large {
                    b.w - 2.0 * pad
                } else {
                    b.w * 0.58 - pad
                };
                let col = width / count as f32;
                for (i, h) in w.hourly.iter().take(count).enumerate() {
                    let cx = (left + col * (i as f32 + 0.5)) * s;
                    centred(
                        pm,
                        fonts,
                        &format!("{:02}", h.hour),
                        cx,
                        (top + 8.0) * s,
                        sc.size_px * 0.78,
                        150,
                        col * s,
                    );
                    glyph_condition(pm, cx, (top + 36.0) * s, 11.0 * s, h.condition);
                    centred(
                        pm,
                        fonts,
                        &degrees(h.temperature),
                        cx,
                        (top + 64.0) * s,
                        sc.size_px * 0.92,
                        230,
                        col * s,
                    );
                }
            }
        }
        WeatherState::Off => {
            title(pm, fonts, b, "Weather", sc);
            let lines = [
                "Weather is off.",
                "Turning it on sends your",
                "approximate location to",
                "open-meteo.com.",
            ];
            for (i, l) in lines.iter().enumerate() {
                text(
                    pm,
                    fonts,
                    l,
                    (b.x + pad) * s,
                    (b.y + 38.0 + i as f32 * 15.0) * s,
                    sc.size_px * 0.82,
                    if i == 0 { 230 } else { 150 },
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
            title(pm, fonts, b, "Weather", sc);
            text(
                pm,
                fonts,
                "Loading\u{2026}",
                (b.x + pad) * s,
                (b.y + b.h / 2.0) * s,
                sc.size_px,
                170,
                (b.w - 2.0 * pad) * s,
            );
        }
        WeatherState::Unavailable => {
            title(pm, fonts, b, "Weather", sc);
            text(
                pm,
                fonts,
                "No forecast. Check your",
                (b.x + pad) * s,
                (b.y + 48.0) * s,
                sc.size_px * 0.88,
                190,
                (b.w - 2.0 * pad) * s,
            );
            text(
                pm,
                fonts,
                "connection and location.",
                (b.x + pad) * s,
                (b.y + 64.0) * s,
                sc.size_px * 0.88,
                190,
                (b.w - 2.0 * pad) * s,
            );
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
    if let Some(path) = rounded(b.x * s, b.y * s, b.w * s, b.h * s, 18.0 * s) {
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
) -> Option<lumen_winapi::controls::Transport> {
    use lumen_winapi::controls::Transport as T;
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
