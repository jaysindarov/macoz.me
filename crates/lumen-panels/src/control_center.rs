//! Drawing the Control Center from its laid-out elements.

use lumen_core::panels::{CcElement, CcShape, SliderKind, Toggle};
use lumen_core::text::Fonts;
use tiny_skia::Pixmap;

use crate::ui::*;

/// Draw every element. `origin` is where the panel's top-left sits in the pixmap (physical px).
pub fn draw(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    elements: &[CcElement],
    s: f32,
    origin: (f32, f32),
    size_px: f32,
) {
    let at = |b: lumen_core::panels::Box2| {
        lumen_core::panels::Box2::new(b.x + origin.0 / s, b.y + origin.1 / s, b.w, b.h)
    };
    for el in elements {
        let b = at(el.bounds);
        let (bx, by, bw, bh) = (b.x * s, b.y * s, b.w * s, b.h * s);
        match &el.shape {
            CcShape::Tile {
                toggle,
                title,
                subtitle,
                on,
            } => {
                fill_round(pm, b, 14.0, if *on { TILE_ON } else { TILE_OFF }, s);
                let (cx, cy) = (bx + 28.0 * s, by + bh / 2.0);
                fill_circle(
                    pm,
                    cx,
                    cy,
                    15.0 * s,
                    if *on {
                        (255, 255, 255, 60)
                    } else {
                        (255, 255, 255, 30)
                    },
                );
                let r = 9.0 * s;
                match toggle {
                    Toggle::Wifi => glyph_wifi(pm, cx, cy, r, INK),
                    Toggle::Bluetooth => glyph_bluetooth(pm, cx, cy, r, INK),
                    Toggle::Focus => glyph_moon(pm, cx, cy, r, INK),
                    Toggle::DarkMode => glyph_appearance(pm, cx, cy, r, INK),
                }
                let tx = bx + 52.0 * s;
                text(
                    pm,
                    fonts,
                    title,
                    tx,
                    by + bh * 0.38,
                    size_px,
                    255,
                    bw - 52.0 * s - 30.0 * s,
                );
                text(
                    pm,
                    fonts,
                    subtitle,
                    tx,
                    by + bh * 0.66,
                    size_px * 0.86,
                    170,
                    bw - 52.0 * s - 30.0 * s,
                );
            }
            CcShape::Chevron(_) => {
                glyph_chevron(pm, bx + bw / 2.0, by + bh / 2.0, 6.0 * s, true, INK)
            }
            CcShape::Slider {
                label,
                value,
                kind,
                muted,
            } => {
                if !label.is_empty() {
                    text(
                        pm,
                        fonts,
                        label,
                        bx + 14.0 * s,
                        by + 14.0 * s,
                        size_px * 0.92,
                        255,
                        bw - 60.0 * s,
                    );
                }
                let t = lumen_core::panels::slider_track(el.bounds);
                let t = at(t);
                let (tx, ty, tw, th) = (t.x * s, t.y * s, t.w * s, t.h * s);
                fill_round(pm, b, 12.0, TILE_OFF, s);
                fill_round(pm, t, 4.0, TRACK, s);
                let filled = tw * value.clamp(0.0, 1.0);
                if filled > 0.5 {
                    if let Some(p) = rounded(tx, ty, filled.max(th), th, th / 2.0) {
                        pm.fill_path(
                            &p,
                            &paint(INK),
                            tiny_skia::FillRule::Winding,
                            tiny_skia::Transform::identity(),
                            None,
                        );
                    }
                }
                fill_circle(pm, tx + filled.max(th / 2.0), ty + th / 2.0, 7.5 * s, INK);
                let (gx, gy) = (bx + 22.0 * s, by + 14.0 * s);
                match kind {
                    SliderKind::Brightness => glyph_sun(pm, gx, gy, 8.0 * s, INK),
                    SliderKind::Volume => glyph_speaker(
                        pm,
                        gx,
                        gy,
                        8.0 * s,
                        lumen_core::menubar::volume_waves((value * 100.0) as u8, *muted),
                        *muted,
                        INK,
                    ),
                    SliderKind::App(_) => {}
                }
            }
            CcShape::SectionTitle(t) => text(
                pm,
                fonts,
                t,
                bx + 4.0 * s,
                by + bh / 2.0,
                size_px * 0.9,
                170,
                bw,
            ),
            CcShape::Row {
                title,
                subtitle,
                selected,
                ..
            } => {
                if *selected {
                    glyph_check(pm, bx + 12.0 * s, by + bh / 2.0, 5.0 * s);
                }
                text(
                    pm,
                    fonts,
                    title,
                    bx + 30.0 * s,
                    by + bh * if subtitle.is_empty() { 0.5 } else { 0.36 },
                    size_px,
                    255,
                    bw - 40.0 * s,
                );
                if !subtitle.is_empty() {
                    text(
                        pm,
                        fonts,
                        subtitle,
                        bx + 30.0 * s,
                        by + bh * 0.72,
                        size_px * 0.82,
                        150,
                        bw - 40.0 * s,
                    );
                }
            }
            CcShape::Hint(t) => text(
                pm,
                fonts,
                t,
                bx + 4.0 * s,
                by + bh / 2.0,
                size_px * 0.9,
                130,
                bw,
            ),
            CcShape::NowPlaying(np) => {
                fill_round(pm, b, 14.0, TILE_OFF, s);
                text(
                    pm,
                    fonts,
                    &np.title,
                    bx + 14.0 * s,
                    by + 18.0 * s,
                    size_px,
                    255,
                    bw - 28.0 * s,
                );
                text(
                    pm,
                    fonts,
                    &np.artist,
                    bx + 14.0 * s,
                    by + 36.0 * s,
                    size_px * 0.86,
                    160,
                    bw - 28.0 * s,
                );
            }
            CcShape::Transport { playing } => {
                // The three transport cells share the tile; each element knows only its own slot.
                let (cx, cy) = (bx + bw / 2.0, by + bh / 2.0);
                let kind = match el.action {
                    Some(lumen_core::panels::CcAction::Previous) => Transport::Previous,
                    Some(lumen_core::panels::CcAction::Next) => Transport::Next,
                    _ => {
                        if *playing {
                            Transport::Pause
                        } else {
                            Transport::Play
                        }
                    }
                };
                glyph_transport(pm, cx, cy, 8.0 * s, kind, INK);
            }
        }
    }
}

fn glyph_check(pm: &mut Pixmap, cx: f32, cy: f32, r: f32) {
    line(
        pm,
        &[
            (cx - r, cy),
            (cx - r * 0.2, cy + r * 0.8),
            (cx + r, cy - r * 0.8),
        ],
        INK,
        r * 0.4,
    );
}
