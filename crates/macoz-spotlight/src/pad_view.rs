//! Painting Launchpad.

use std::collections::HashMap;

use macoz_core::launchpad::{Cell, Tab};
use macoz_core::panels::Box2;
use macoz_core::text::Fonts;
use macoz_ui::{arc, fill_round, line, text, INK, TILE_ON};
use tiny_skia::{Pixmap, PixmapPaint, Transform};

use crate::pad::{
    folder_cell, folder_panel, tab_order, DragSrc, Pad, MENU_ITEMS, MENU_ROW, MENU_W,
};

const ICON: f32 = 72.0;

pub fn icon_key(aumid: &str) -> String {
    format!("pad:{aumid}")
}

#[allow(clippy::too_many_arguments)]
fn blit(pm: &mut Pixmap, icon: &Pixmap, cx: f32, cy: f32, size: f32, s: f32, opacity: f32) {
    let px = size * s;
    let scale = px / icon.width() as f32;
    pm.draw_pixmap(
        0,
        0,
        icon.as_ref(),
        &PixmapPaint {
            opacity,
            quality: tiny_skia::FilterQuality::Bilinear,
            ..PixmapPaint::default()
        },
        Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            (cx * s - px / 2.0).round(),
            (cy * s - px / 2.0).round(),
        ),
        None,
    );
}

/// Left-aligned text at a centre line, cut with an ellipsis to `max_w` logical pixels.
#[allow(clippy::too_many_arguments)]
fn label(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    t: &str,
    cx: f32,
    cy: f32,
    size: f32,
    alpha: u8,
    max_w: f32,
    s: f32,
) {
    let shown = fonts.fit(t, size * s, max_w * s);
    let w = fonts.measure(&shown, size * s);
    text(
        pm,
        fonts,
        &shown,
        cx * s - w / 2.0,
        cy * s,
        size * s,
        alpha,
        max_w * s + 8.0,
    );
}

#[allow(clippy::too_many_arguments)]
fn app_icon(
    pm: &mut Pixmap,
    icons: &HashMap<String, Pixmap>,
    aumid: &str,
    cx: f32,
    cy: f32,
    size: f32,
    s: f32,
    opacity: f32,
) {
    match icons.get(&icon_key(aumid)) {
        Some(i) => blit(pm, i, cx, cy, size, s, opacity),
        None => fill_round(
            pm,
            Box2::new(cx - size / 2.0, cy - size / 2.0, size, size),
            size * 0.22,
            (255, 255, 255, 40),
            s,
        ),
    }
}

pub fn draw(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    pad: &mut Pad,
    icons: &HashMap<String, Pixmap>,
    s: f32,
) {
    // The desktop, heavily frosted and dimmed, as macOS shows behind its app grid.
    let full = tiny_skia::PathBuilder::from_rect(
        tiny_skia::Rect::from_xywh(0.0, 0.0, pm.width() as f32, pm.height() as f32)
            .expect("a non-empty screen"),
    );
    if !macoz_ui::glass::fill_glass(pm, &full, (12, 14, 24, 96)) {
        pm.fill(tiny_skia::Color::from_rgba8(8, 10, 18, 226));
    }
    let geo = pad.geo;
    pad.hits.tabs.clear();
    pad.hits.folder_title = None;
    pad.hits.confirm = None;

    // ---- tabs ----
    let tabs = tab_order();
    let size = 14.0;
    let widths: Vec<f32> = tabs
        .iter()
        .map(|t| {
            let name = match t {
                Tab::All => "All",
                Tab::Category(c) => c.short(),
            };
            fonts.measure(name, size * s) / s + 28.0
        })
        .collect();
    let total: f32 = widths.iter().sum::<f32>() + (tabs.len() as f32 - 1.0) * 6.0;
    let mut x = (geo.w - total) / 2.0;
    let hover = pad.drag.as_ref().filter(|d| d.active).map(|d| d.at);
    for (t, w) in tabs.iter().zip(&widths) {
        let b = Box2::new(x, 22.0, *w, 32.0);
        let name = match t {
            Tab::All => "All",
            Tab::Category(c) => c.short(),
        };
        let over =
            hover.is_some_and(|(hx, hy)| b.contains(hx, hy)) && matches!(t, Tab::Category(_));
        if *t == pad.tab || over {
            fill_round(pm, b, 16.0, (255, 255, 255, if over { 80 } else { 46 }), s);
        }
        label(
            pm,
            fonts,
            name,
            x + w / 2.0,
            38.0,
            size,
            if *t == pad.tab { 255 } else { 170 },
            *w,
            s,
        );
        pad.hits.tabs.push((b, *t));
        x += w + 6.0;
    }

    // ---- search ----
    let field = Box2::new((geo.w - 340.0) / 2.0, 76.0, 340.0, 38.0);
    fill_round(pm, field, 19.0, (255, 255, 255, 30), s);
    let (mx, my) = (field.x + 22.0, field.y + 19.0);
    arc(
        pm,
        (mx - 1.5) * s,
        (my - 1.5) * s,
        6.0 * s,
        0.0,
        359.9,
        (255, 255, 255, 150),
        1.6 * s,
    );
    line(
        pm,
        &[
            ((mx + 3.0) * s, (my + 3.0) * s),
            ((mx + 8.0) * s, (my + 8.0) * s),
        ],
        (255, 255, 255, 150),
        1.8 * s,
    );
    if pad.query.is_empty() {
        text(
            pm,
            fonts,
            "Search",
            (field.x + 42.0) * s,
            (field.y + 19.0) * s,
            15.0 * s,
            110,
            260.0 * s,
        );
    } else {
        let shown = fonts.fit(&pad.query, 15.0 * s, 270.0 * s);
        text(
            pm,
            fonts,
            &shown,
            (field.x + 42.0) * s,
            (field.y + 19.0) * s,
            15.0 * s,
            255,
            280.0 * s,
        );
        let w = fonts.measure(&shown, 15.0 * s);
        line(
            pm,
            &[
                ((field.x + 42.0) * s + w + 2.0 * s, (field.y + 8.0) * s),
                ((field.x + 42.0) * s + w + 2.0 * s, (field.y + 30.0) * s),
            ],
            TILE_ON,
            1.5 * s,
        );
    }

    // ---- grid ----
    let dragging = pad
        .drag
        .as_ref()
        .filter(|d| d.active)
        .map(|d| d.src.clone());
    // Drawn into its own layer, then laid down through a mask that fades it out at the top
    // and bottom of the scrolling area.
    let outer = pm;
    let Some(mut layer) = Pixmap::new(outer.width(), outer.height()) else {
        return;
    };
    let pm = &mut layer;
    for (global, cell) in pad.visible_cells() {
        let b = geo.cell(global, pad.scroll);
        let cx = b.x + b.w / 2.0;
        if pad.sel == Some(global) {
            fill_round(
                pm,
                Box2::new(b.x + 6.0, b.y + 4.0, b.w - 12.0, b.h - 12.0),
                16.0,
                (255, 255, 255, 34),
                s,
            );
        }
        match cell {
            Cell::App(a) => {
                let ghosted = matches!(&dragging, Some(DragSrc::Cell(g)) if *g == global);
                app_icon(
                    pm,
                    icons,
                    a,
                    cx,
                    b.y + 54.0,
                    ICON,
                    s,
                    if ghosted { 0.25 } else { 1.0 },
                );
                let name = pad.app(a).map_or(a.as_str(), |x| x.name.as_str());
                label(
                    pm,
                    fonts,
                    name,
                    cx,
                    b.y + 112.0,
                    13.0,
                    if ghosted { 90 } else { 235 },
                    b.w - 16.0,
                    s,
                );
            }
            Cell::Folder { name, apps, .. } => {
                let tile = Box2::new(cx - 40.0, b.y + 14.0, 80.0, 80.0);
                fill_round(pm, tile, 20.0, (255, 255, 255, 52), s);
                for (i, a) in apps.iter().take(9).enumerate() {
                    let (c, r) = ((i % 3) as f32, (i / 3) as f32);
                    app_icon(
                        pm,
                        icons,
                        a,
                        tile.x + 17.0 + c * 23.0,
                        tile.y + 17.0 + r * 23.0,
                        20.0,
                        s,
                        1.0,
                    );
                }
                label(pm, fonts, name, cx, b.y + 112.0, 13.0, 235, b.w - 16.0, s);
            }
        }
    }
    {
        let pm = outer;
        if let Some(mask) = fade_mask(pm.width(), pm.height(), geo.y0, geo.view_bottom(), s) {
            pm.draw_pixmap(
                0,
                0,
                layer.as_ref(),
                &tiny_skia::PixmapPaint::default(),
                tiny_skia::Transform::identity(),
                Some(&mask),
            );
        }
        // A slim scroll indicator on the right while there is more to see.
        let max = pad.max_scroll();
        if max > 0.0 {
            let track = geo.view_bottom() - geo.y0 - 20.0;
            let content = track + max;
            let thumb = (track * track / content).max(36.0);
            let top = geo.y0 + 10.0 + (track - thumb) * pad.scroll / max;
            fill_round(
                pm,
                Box2::new(geo.w - 22.0, top, 5.0, thumb),
                2.5,
                (255, 255, 255, 90),
                s,
            );
        }
        draw_rest(pm, fonts, pad, icons, s);
    }
}

/// Everything drawn over the grid: the empty message, an open folder, menus, toasts.
fn draw_rest(
    pm: &mut Pixmap,
    fonts: &mut Fonts,
    pad: &mut Pad,
    icons: &HashMap<String, Pixmap>,
    s: f32,
) {
    let geo = pad.geo;
    let dragging = pad
        .drag
        .as_ref()
        .filter(|d| d.active)
        .map(|d| d.src.clone());
    if pad.cells.is_empty() {
        let msg = if pad.query.is_empty() {
            "No apps here yet"
        } else {
            "No matching apps"
        };
        label(
            pm,
            fonts,
            msg,
            geo.w / 2.0,
            geo.y0 + 120.0,
            16.0,
            140,
            400.0,
            s,
        );
    }

    // ---- open folder ----
    if let Some(f) = pad.folder {
        let apps = pad.folder_apps();
        if let Some(macoz_core::launchpad::Entry::Folder { name, .. }) = pad.arr.items.get(f) {
            let panel = folder_panel(&geo, apps.len());
            fill_round(pm, Box2::new(0.0, 0.0, geo.w, geo.h), 0.0, (0, 0, 0, 90), s);
            fill_round(pm, panel, 26.0, (44, 46, 60, 248), s);
            let title = pad.renaming.clone().unwrap_or_else(|| name.clone());
            let tb = Box2::new(panel.x + panel.w / 2.0 - 130.0, panel.y + 18.0, 260.0, 40.0);
            if pad.renaming.is_some() {
                fill_round(pm, tb, 10.0, (255, 255, 255, 30), s);
            }
            label(
                pm,
                fonts,
                &title,
                panel.x + panel.w / 2.0,
                panel.y + 38.0,
                20.0,
                255,
                250.0,
                s,
            );
            pad.hits.folder_title = Some(tb);
            for (i, a) in apps.iter().enumerate() {
                let b = folder_cell(panel, i);
                let ghosted = matches!(&dragging, Some(DragSrc::FolderApp { aumid }) if aumid == a);
                app_icon(
                    pm,
                    icons,
                    a,
                    b.x + b.w / 2.0,
                    b.y + 44.0,
                    64.0,
                    s,
                    if ghosted { 0.25 } else { 1.0 },
                );
                let nm = pad.app(a).map_or(a.as_str(), |x| x.name.as_str());
                label(
                    pm,
                    fonts,
                    nm,
                    b.x + b.w / 2.0,
                    b.y + 100.0,
                    13.0,
                    235,
                    b.w - 12.0,
                    s,
                );
            }
        }
    }

    // ---- dragged icon ----
    if let Some(d) = pad.drag.as_ref().filter(|d| d.active) {
        app_icon(
            pm,
            icons,
            &d.aumid,
            d.at.0,
            d.at.1 - 6.0,
            ICON * 1.08,
            s,
            0.92,
        );
    }

    // ---- context menu ----
    if let Some(m) = &pad.menu {
        let h = MENU_ITEMS.len() as f32 * MENU_ROW + 12.0;
        fill_round(
            pm,
            Box2::new(m.x, m.y, MENU_W, h),
            12.0,
            (50, 52, 66, 250),
            s,
        );
        for (i, item) in MENU_ITEMS.iter().enumerate() {
            text(
                pm,
                fonts,
                item,
                (m.x + 18.0) * s,
                (m.y + 6.0 + i as f32 * MENU_ROW + MENU_ROW / 2.0) * s,
                14.0 * s,
                240,
                (MENU_W - 30.0) * s,
            );
        }
    }

    // ---- uninstall confirmation ----
    if let Some(app) = pad.confirm.clone() {
        fill_round(
            pm,
            Box2::new(0.0, 0.0, geo.w, geo.h),
            0.0,
            (0, 0, 0, 120),
            s,
        );
        let b = Box2::new((geo.w - 400.0) / 2.0, (geo.h - 190.0) / 2.0, 400.0, 190.0);
        fill_round(pm, b, 20.0, (44, 46, 60, 252), s);
        app_icon(pm, icons, &app.aumid, b.x + 200.0, b.y + 40.0, 44.0, s, 1.0);
        label(
            pm,
            fonts,
            &format!("Uninstall {}?", app.name),
            b.x + 200.0,
            b.y + 84.0,
            17.0,
            255,
            360.0,
            s,
        );
        label(
            pm,
            fonts,
            "The app and its data are removed from this PC.",
            b.x + 200.0,
            b.y + 108.0,
            12.5,
            150,
            360.0,
            s,
        );
        let cancel = Box2::new(b.x + 28.0, b.y + 132.0, 164.0, 40.0);
        let ok = Box2::new(b.x + 208.0, b.y + 132.0, 164.0, 40.0);
        fill_round(pm, cancel, 12.0, (255, 255, 255, 40), s);
        fill_round(pm, ok, 12.0, (232, 66, 58, 255), s);
        label(
            pm,
            fonts,
            "Cancel",
            cancel.x + 82.0,
            cancel.y + 20.0,
            14.5,
            240,
            150.0,
            s,
        );
        label(
            pm,
            fonts,
            "Uninstall",
            ok.x + 82.0,
            ok.y + 20.0,
            14.5,
            255,
            150.0,
            s,
        );
        pad.hits.confirm = Some((cancel, ok));
    }

    // ---- toast ----
    if let Some((msg, _)) = &pad.toast {
        let w = fonts.measure(msg, 14.0 * s) / s + 40.0;
        let b = Box2::new((geo.w - w) / 2.0, geo.h - 96.0, w, 38.0);
        fill_round(pm, b, 19.0, (50, 52, 66, 250), s);
        label(pm, fonts, msg, geo.w / 2.0, b.y + 19.0, 14.0, 245, w, s);
    }
    let _ = INK;
}

/// Opaque between `top` and `bottom` (logical pixels), fading to clear over about 28 pixels at
/// each end, so icons scroll in and out softly instead of being cut off.
fn fade_mask(w: u32, h: u32, top: f32, bottom: f32, s: f32) -> Option<tiny_skia::Mask> {
    let mut mask = tiny_skia::Mask::new(w, h)?;
    let fade = 28.0 * s;
    let (t, b) = (top * s - 8.0 * s, bottom * s);
    let data = mask.data_mut();
    for y in 0..h as usize {
        let yf = y as f32;
        let a = ((yf - t) / fade).min((b - yf) / fade).clamp(0.0, 1.0);
        let v = (a * 255.0) as u8;
        data[y * w as usize..(y + 1) * w as usize].fill(v);
    }
    Some(mask)
}
