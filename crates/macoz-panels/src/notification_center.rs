//! Drawing the Notification Center's notification section.

use macoz_core::notifications::{NcElement, NcShape};
use macoz_core::text::Fonts;
use tiny_skia::Pixmap;

use macoz_ui::*;

/// `text` broken into lines no wider than `max_w`, at most `max_lines`, the last one cut with an
/// ellipsis when there is more.
pub fn wrap(
    fonts: &mut Fonts,
    text: &str,
    size_px: f32,
    max_w: f32,
    max_lines: usize,
) -> Vec<String> {
    let mut lines: Vec<String> = Vec::new();
    let mut current = String::new();
    for word in text.split_whitespace() {
        let candidate = if current.is_empty() {
            word.to_string()
        } else {
            format!("{current} {word}")
        };
        if fonts.measure(&candidate, size_px) <= max_w || current.is_empty() {
            current = candidate;
        } else {
            lines.push(std::mem::take(&mut current));
            current = word.to_string();
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    if lines.len() > max_lines {
        lines.truncate(max_lines);
        if let Some(last) = lines.last_mut() {
            let cut = fonts.fit(&format!("{last}\u{2026}\u{2026}"), size_px, max_w);
            *last = cut;
        }
    }
    lines
}

pub fn draw(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    elements: &[NcElement],
    s: f32,
    origin: (f32, f32),
    size_px: f32,
) {
    for el in elements {
        let b = macoz_core::panels::Box2::new(
            el.bounds.x + origin.0 / s,
            el.bounds.y + origin.1 / s,
            el.bounds.w,
            el.bounds.h,
        );
        let (bx, by, bw, bh) = (b.x * s, b.y * s, b.w * s, b.h * s);
        match &el.shape {
            NcShape::Title(t) => text_on_glass(
                pm,
                fonts,
                t,
                bx + 2.0 * s,
                by + bh / 2.0,
                size_px * 1.35,
                255,
                bw,
            ),
            NcShape::FocusToggle { on } => {
                if !*on && glass::has_backdrop() {
                    glass::glass(pm, b, 14.0, glass::TINT_CARD, s);
                } else {
                    fill_round(pm, b, 14.0, if *on { TILE_ON } else { TILE_OFF }, s);
                }
                glyph_moon(pm, bx + 16.0 * s, by + bh / 2.0, 6.5 * s, INK);
                text(
                    pm,
                    fonts,
                    "Focus",
                    bx + 30.0 * s,
                    by + bh / 2.0,
                    size_px * 0.92,
                    255,
                    bw - 34.0 * s,
                );
            }
            NcShape::ClearAllButton => {
                if glass::has_backdrop() {
                    glass::glass(pm, b, 14.0, glass::TINT_CARD, s);
                } else {
                    fill_round(pm, b, 14.0, TILE_OFF, s);
                }
                text(
                    pm,
                    fonts,
                    "Clear",
                    bx + 16.0 * s,
                    by + bh / 2.0,
                    size_px * 0.92,
                    255,
                    bw - 20.0 * s,
                );
            }
            NcShape::GroupHeader { name, count } => {
                text(
                    pm,
                    fonts,
                    name,
                    bx + 4.0 * s,
                    by + bh / 2.0,
                    size_px * 0.9,
                    190,
                    bw - 40.0 * s,
                );
                if *count > 1 {
                    let w = fonts.measure(name, size_px * 0.9);
                    text(
                        pm,
                        fonts,
                        &format!("· {count}"),
                        bx + 12.0 * s + w,
                        by + bh / 2.0,
                        size_px * 0.9,
                        120,
                        60.0 * s,
                    );
                }
            }
            NcShape::GroupClear | NcShape::CardDismiss => {
                let (cx, cy) = (bx + bw / 2.0, by + bh / 2.0);
                let r = 4.0 * s;
                fill_circle(pm, cx, cy, 8.5 * s, (255, 255, 255, 26));
                line(pm, &[(cx - r, cy - r), (cx + r, cy + r)], INK, 1.3 * s);
                line(pm, &[(cx - r, cy + r), (cx + r, cy - r)], INK, 1.3 * s);
            }
            NcShape::Card {
                title,
                body,
                time,
                stacked,
            } => {
                let back = macoz_core::panels::Box2::new(b.x + 8.0, b.y + 6.0, b.w - 16.0, b.h);
                if glass::has_backdrop() {
                    // Each notification is its own pane of glass, as on macOS.
                    if *stacked {
                        glass::glass(pm, back, 16.0, glass::TINT_CARD, s);
                    }
                    glass::glass(pm, b, 16.0, glass::TINT_CARD, s);
                } else {
                    if *stacked {
                        fill_round(pm, back, 12.0, (255, 255, 255, 14), s);
                    }
                    fill_round(pm, b, 12.0, (255, 255, 255, 30), s);
                }
                let tw = fonts.measure(time, size_px * 0.78);
                text(
                    pm,
                    fonts,
                    title,
                    bx + 12.0 * s,
                    by + 17.0 * s,
                    size_px,
                    255,
                    bw - 24.0 * s - tw - 32.0 * s,
                );
                text(
                    pm,
                    fonts,
                    time,
                    bx + bw - 34.0 * s - tw,
                    by + 17.0 * s,
                    size_px * 0.78,
                    130,
                    tw + 4.0,
                );
                let lines = wrap(fonts, body, size_px * 0.9, bw - 24.0 * s, 2);
                for (i, l) in lines.iter().enumerate() {
                    text(
                        pm,
                        fonts,
                        l,
                        bx + 12.0 * s,
                        by + (34.0 + i as f32 * 15.0) * s,
                        size_px * 0.9,
                        170,
                        bw - 24.0 * s,
                    );
                }
            }
            NcShape::More { text: t } => {
                let w = fonts.measure(t, size_px * 0.88);
                text(
                    pm,
                    fonts,
                    t,
                    bx + (bw - w) / 2.0,
                    by + bh / 2.0,
                    size_px * 0.88,
                    150,
                    bw,
                );
            }
            NcShape::Message { text: t } => {
                for (i, l) in wrap(fonts, t, size_px * 0.95, bw, 3).iter().enumerate() {
                    text(
                        pm,
                        fonts,
                        l,
                        bx + 2.0 * s,
                        by + (10.0 + i as f32 * 16.0) * s,
                        size_px * 0.95,
                        170,
                        bw,
                    );
                }
            }
            NcShape::Button { text: t } => {
                fill_round(pm, b, 10.0, TILE_ON, s);
                let w = fonts.measure(t, size_px);
                text(
                    pm,
                    fonts,
                    t,
                    bx + (bw - w) / 2.0,
                    by + bh / 2.0,
                    size_px,
                    255,
                    bw,
                );
            }
        }
    }
}
