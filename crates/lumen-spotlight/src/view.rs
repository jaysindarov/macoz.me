//! Painting Spotlight: the search field, the result rows, and the icons that stand for results.

use std::collections::HashMap;

use lumen_core::panels::Box2;
use lumen_core::search::{Action, Kind, SearchResult};
use lumen_core::text::Fonts;
use lumen_ui::{arc, fill_round, line, panel_body, text, INK, TILE_ON};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

/// Logical sizes.
pub const WIDTH: f32 = 680.0;
pub const SHADOW: f32 = 18.0;
pub const PAD: f32 = 12.0;
pub const FIELD_H: f32 = 52.0;
pub const ROW_H: f32 = 48.0;
pub const RADIUS: f32 = 18.0;
pub const ICON: f32 = 32.0;
/// The preview pane to the right of the list.
pub const PREVIEW_W: f32 = 290.0;
const PANE_MIN_H: f32 = 330.0;

/// What the preview pane shows for the highlighted file.
pub struct Preview {
    pub path: String,
    pub title: String,
    /// Short facts under the title: kind, size, date, length...
    pub facts: Vec<String>,
    /// First lines of a text file.
    pub text: Vec<String>,
    /// A thumbnail or cover, premultiplied.
    pub image: Option<Pixmap>,
}

/// Everything the painter needs.
pub struct Model<'a> {
    pub query: &'a str,
    pub results: &'a [SearchResult],
    pub selected: usize,
    pub status: &'a str,
    pub icons: &'a HashMap<String, Pixmap>,
    /// Room for the preview pane (some result is a file or folder).
    pub wide: bool,
    pub preview: Option<&'a Preview>,
}

/// Width of the body, with or without the preview pane.
pub fn body_width(wide: bool) -> f32 {
    WIDTH + if wide { PREVIEW_W } else { 0.0 }
}

/// Height of the body for `rows` results (and whether there is a hint line).
pub fn body_height(rows: usize, show_hint: bool, wide: bool) -> f32 {
    let list = if rows > 0 {
        rows as f32 * ROW_H + PAD
    } else if show_hint {
        58.0
    } else {
        0.0
    };
    let h = PAD + FIELD_H + list + PAD * 0.5;
    if wide {
        h.max(PANE_MIN_H)
    } else {
        h
    }
}

/// Top of result row `i`, relative to the body.
pub fn row_top(i: usize) -> f32 {
    PAD + FIELD_H + 6.0 + i as f32 * ROW_H
}

/// Which row is at body-relative `y`.
pub fn row_at(y: f32, rows: usize) -> Option<usize> {
    let rel = y - (PAD + FIELD_H + 6.0);
    if rel < 0.0 {
        return None;
    }
    let i = (rel / ROW_H) as usize;
    (i < rows).then_some(i)
}

fn magnifier(pm: &mut Pixmap, cx: f32, cy: f32, r: f32) {
    let c = (255, 255, 255, 170);
    arc(
        pm,
        cx - r * 0.15,
        cy - r * 0.15,
        r * 0.65,
        0.0,
        359.9,
        c,
        r * 0.17,
    );
    line(
        pm,
        &[
            (cx + r * 0.32, cy + r * 0.32),
            (cx + r * 0.85, cy + r * 0.85),
        ],
        c,
        r * 0.2,
    );
}

/// A tile with a symbol for results that have no icon of their own.
fn glyph(pm: &mut Pixmap, kind: Kind, cx: f32, cy: f32, r: f32) {
    let (bg, ink): ((u8, u8, u8, u8), _) = match kind {
        Kind::Calc | Kind::Convert => ((255, 149, 0, 255), INK),
        Kind::Setting => ((142, 142, 147, 255), INK),
        Kind::Clipboard => ((88, 86, 214, 255), INK),
        Kind::Command => ((40, 40, 44, 255), INK),
        Kind::Web => ((10, 132, 255, 255), INK),
        Kind::Folder => ((90, 170, 245, 255), INK),
        Kind::File => ((235, 235, 240, 255), (60, 60, 67, 255)),
        Kind::App => ((120, 120, 128, 255), INK),
    };
    fill_round(
        pm,
        Box2::new((cx - r) / 1.0, (cy - r) / 1.0, r * 2.0, r * 2.0),
        r * 0.45,
        bg,
        1.0,
    );
    let u = r * 0.5;
    match kind {
        Kind::Calc => {
            line(
                pm,
                &[(cx - u, cy - u * 0.35), (cx + u, cy - u * 0.35)],
                ink,
                r * 0.14,
            );
            line(
                pm,
                &[(cx - u, cy + u * 0.35), (cx + u, cy + u * 0.35)],
                ink,
                r * 0.14,
            );
        }
        Kind::Convert => {
            line(
                pm,
                &[
                    (cx - u, cy - u * 0.4),
                    (cx + u, cy - u * 0.4),
                    (cx + u * 0.5, cy - u * 0.9),
                ],
                ink,
                r * 0.13,
            );
            line(
                pm,
                &[
                    (cx + u, cy + u * 0.4),
                    (cx - u, cy + u * 0.4),
                    (cx - u * 0.5, cy + u * 0.9),
                ],
                ink,
                r * 0.13,
            );
        }
        Kind::Setting => {
            arc(pm, cx, cy, u * 0.55, 0.0, 359.9, ink, r * 0.16);
            for i in 0..8 {
                let a = (i as f32 * 45.0).to_radians();
                line(
                    pm,
                    &[
                        (cx + u * 0.85 * a.cos(), cy + u * 0.85 * a.sin()),
                        (cx + u * 1.2 * a.cos(), cy + u * 1.2 * a.sin()),
                    ],
                    ink,
                    r * 0.2,
                );
            }
        }
        Kind::Clipboard => {
            fill_round(
                pm,
                Box2::new(cx - u * 0.9, cy - u * 0.95, u * 1.8, u * 2.1),
                u * 0.3,
                ink,
                1.0,
            );
            fill_round(
                pm,
                Box2::new(cx - u * 0.45, cy - u * 1.2, u * 0.9, u * 0.5),
                u * 0.2,
                (60, 60, 140, 255),
                1.0,
            );
        }
        Kind::Command => {
            line(
                pm,
                &[
                    (cx - u, cy - u * 0.7),
                    (cx - u * 0.1, cy),
                    (cx - u, cy + u * 0.7),
                ],
                ink,
                r * 0.15,
            );
            line(
                pm,
                &[(cx + u * 0.1, cy + u * 0.7), (cx + u, cy + u * 0.7)],
                ink,
                r * 0.15,
            );
        }
        Kind::Web => {
            arc(pm, cx, cy, u * 1.05, 0.0, 359.9, ink, r * 0.12);
            line(
                pm,
                &[(cx - u * 1.05, cy), (cx + u * 1.05, cy)],
                ink,
                r * 0.1,
            );
            arc(pm, cx, cy, u * 0.5, 90.0, 270.0, ink, r * 0.1);
            arc(pm, cx, cy, u * 0.5, -90.0, 90.0, ink, r * 0.1);
        }
        Kind::Folder => {
            fill_round(
                pm,
                Box2::new(cx - u, cy - u * 0.7, u * 2.0, u * 1.5),
                u * 0.25,
                ink,
                1.0,
            );
        }
        Kind::File => {
            fill_round(
                pm,
                Box2::new(cx - u * 0.7, cy - u, u * 1.4, u * 2.0),
                u * 0.2,
                (150, 150, 160, 255),
                1.0,
            );
            for k in 0..3 {
                let y = cy - u * 0.35 + k as f32 * u * 0.45;
                line(
                    pm,
                    &[(cx - u * 0.4, y), (cx + u * 0.4, y)],
                    (235, 235, 240, 255),
                    r * 0.1,
                );
            }
        }
        Kind::App => {}
    }
}

/// The key under which a result's icon is cached, if it has a shell icon.
pub fn icon_key(r: &SearchResult) -> Option<String> {
    match (&r.kind, &r.action) {
        (Kind::App, Action::Launch(aumid)) => Some(format!("app:{aumid}")),
        (Kind::File | Kind::Folder, Action::OpenPath(p)) => {
            Some(format!("file:{}", p.to_ascii_lowercase()))
        }
        _ => None,
    }
}

fn kind_label(k: Kind) -> &'static str {
    match k {
        Kind::App => "Application",
        Kind::Calc | Kind::Convert => "Calculator",
        Kind::Setting => "Settings",
        Kind::File => "File",
        Kind::Folder => "Folder",
        Kind::Clipboard => "Clipboard",
        Kind::Command => "Command",
        Kind::Web => "Web",
    }
}

/// Paint the whole surface (`pm` is the window, shadow included). `s` is the scale.
pub fn draw(pm: &mut Pixmap, fonts: &mut Fonts, m: &Model, s: f32) {
    let rows = m.results.len();
    let hint = m.query.is_empty();
    let body = Box2::new(
        SHADOW * s,
        SHADOW * s,
        body_width(m.wide) * s,
        body_height(rows, hint, m.wide) * s,
    );
    panel_body(pm, body, RADIUS, s);
    let (ox, oy) = (SHADOW * s, SHADOW * s);

    // The search field.
    magnifier(
        pm,
        ox + (PAD + 22.0) * s,
        oy + (PAD + FIELD_H / 2.0) * s,
        11.0 * s,
    );
    let text_x = ox + (PAD + 46.0) * s;
    let cy = oy + (PAD + FIELD_H / 2.0) * s;
    let field_w = (WIDTH - 2.0 * PAD - 60.0) * s;
    if m.query.is_empty() {
        text(
            pm,
            fonts,
            "Spotlight Search",
            text_x,
            cy,
            21.0 * s,
            110,
            field_w,
        );
    } else {
        // Show the end of a long query, with the caret after it.
        let size = 21.0 * s;
        let mut shown = m.query.to_string();
        while fonts.measure(&shown, size) > field_w && shown.chars().count() > 1 {
            shown = shown.chars().skip(1).collect();
        }
        text(pm, fonts, &shown, text_x, cy, size, 255, field_w + 40.0 * s);
        let w = fonts.measure(&shown, size);
        line(
            pm,
            &[
                (text_x + w + 2.0 * s, cy - 12.0 * s),
                (text_x + w + 2.0 * s, cy + 12.0 * s),
            ],
            TILE_ON,
            1.6 * s,
        );
    }

    if rows == 0 {
        if hint {
            let msg = if m.status.is_empty() {
                "Try an app name, 2+2, 5 km in mi, or > command"
            } else {
                m.status
            };
            text(
                pm,
                fonts,
                msg,
                text_x,
                oy + (PAD + FIELD_H + 28.0) * s,
                13.0 * s,
                120,
                field_w,
            );
        }
        return;
    }
    // Hairline under the field.
    line(
        pm,
        &[
            (ox + PAD * s, oy + (PAD + FIELD_H + 2.0) * s),
            (ox + (WIDTH - PAD) * s, oy + (PAD + FIELD_H + 2.0) * s),
        ],
        (255, 255, 255, 30),
        s,
    );
    for (i, r) in m.results.iter().enumerate() {
        let top = row_top(i);
        let b = Box2::new(PAD, top, WIDTH - 2.0 * PAD, ROW_H - 4.0);
        let selected = i == m.selected;
        if selected {
            fill_round(
                pm,
                Box2::new(b.x + ox / s, b.y + oy / s, b.w, b.h),
                10.0,
                TILE_ON,
                s,
            );
        }
        let (icx, icy) = (
            ox + (PAD + 10.0 + ICON / 2.0) * s,
            oy + (top + (ROW_H - 4.0) / 2.0) * s,
        );
        match icon_key(r).and_then(|k| m.icons.get(&k)) {
            Some(icon) => {
                let size = ICON * s;
                let scale = size / icon.width() as f32;
                pm.draw_pixmap(
                    0,
                    0,
                    icon.as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..PixmapPaint::default()
                    },
                    Transform::from_row(
                        scale,
                        0.0,
                        0.0,
                        scale,
                        (icx - size / 2.0).round(),
                        (icy - size / 2.0).round(),
                    ),
                    None,
                );
            }
            None => glyph(pm, r.kind, icx, icy, ICON * 0.5 * s),
        }
        let tx = icx + (ICON / 2.0 + 12.0) * s;
        let label_w = 96.0 * s;
        let avail = ox + (WIDTH - PAD - 12.0) * s - tx - label_w;
        let big = matches!(r.kind, Kind::Calc | Kind::Convert);
        text(
            pm,
            fonts,
            &r.title,
            tx,
            icy - if r.subtitle.is_empty() { 0.0 } else { 8.0 * s },
            if big { 19.0 } else { 15.0 } * s,
            255,
            avail,
        );
        if !r.subtitle.is_empty() {
            text(
                pm,
                fonts,
                &r.subtitle,
                tx,
                icy + 10.0 * s,
                11.5 * s,
                if selected { 200 } else { 120 },
                avail,
            );
        }
        let label = kind_label(r.kind);
        let lw = fonts.measure(label, 11.5 * s);
        text(
            pm,
            fonts,
            label,
            ox + (WIDTH - PAD - 14.0) * s - lw,
            icy,
            11.5 * s,
            if selected { 220 } else { 100 },
            label_w,
        );
    }
    if m.wide {
        draw_preview(
            pm,
            fonts,
            m.preview,
            s,
            ox,
            oy,
            body_height(rows, hint, m.wide),
        );
    }
}

/// The right-hand pane: thumbnail, name, facts, and for text files the first lines.
fn draw_preview(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    preview: Option<&Preview>,
    s: f32,
    ox: f32,
    oy: f32,
    body_h: f32,
) {
    let x0 = ox + WIDTH * s;
    line(
        pm,
        &[
            (x0, oy + (PAD + FIELD_H + 10.0) * s),
            (x0, oy + (body_h - PAD) * s),
        ],
        (255, 255, 255, 30),
        s,
    );
    let Some(p) = preview else { return };
    let inner = (PREVIEW_W - 2.0 * PAD - 8.0) * s;
    let left = x0 + (PAD + 4.0) * s;
    let mut y = oy + (PAD + FIELD_H + 18.0) * s;
    if let Some(img) = &p.image {
        // Fit inside a square, centred.
        let box_h = (if p.text.is_empty() { 170.0 } else { 120.0 }) * s;
        let scale = (inner / img.width() as f32)
            .min(box_h / img.height() as f32)
            .min(1.0);
        let (w, h) = (img.width() as f32 * scale, img.height() as f32 * scale);
        pm.draw_pixmap(
            0,
            0,
            img.as_ref(),
            &PixmapPaint {
                quality: tiny_skia::FilterQuality::Bilinear,
                ..PixmapPaint::default()
            },
            Transform::from_row(
                scale,
                0.0,
                0.0,
                scale,
                (left + (inner - w) / 2.0).round(),
                (y + (box_h - h) / 2.0).round(),
            ),
            None,
        );
        y += box_h + 14.0 * s;
    }
    text(pm, fonts, &p.title, left, y + 8.0 * s, 15.0 * s, 255, inner);
    y += 24.0 * s;
    for fact in &p.facts {
        text(pm, fonts, fact, left, y + 7.0 * s, 12.0 * s, 140, inner);
        y += 18.0 * s;
    }
    y += 6.0 * s;
    for l in &p.text {
        if y > oy + (body_h - PAD - 6.0) * s {
            break;
        }
        text(pm, fonts, l, left, y + 6.0 * s, 11.0 * s, 170, inner);
        y += 15.0 * s;
    }
}
