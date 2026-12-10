//! Small drawing helpers shared by the switcher, Mission Control and the traffic lights.

use macoz_core::geometry::Rect;
use macoz_winapi::capture::Picture;
use tiny_skia::{FillRule, FilterQuality, Paint, Pattern, Pixmap, SpreadMode, Transform};

/// A picture (straight RGBA) as a premultiplied pixmap.
pub fn to_pixmap(p: &Picture) -> Option<Pixmap> {
    let mut data = p.rgba.clone();
    for px in data.chunks_exact_mut(4) {
        let a = px[3] as u32;
        if a != 255 {
            for c in &mut px[..3] {
                *c = (*c as u32 * a / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(p.width, p.height)?)
}

/// Draw `src` scaled into `dst` with rounded corners.
pub fn draw_rounded(pm: &mut Pixmap, src: &Pixmap, dst: Rect, radius: f32) {
    let (w, h) = (dst.width() as f32, dst.height() as f32);
    if w < 1.0 || h < 1.0 {
        return;
    }
    let Some(path) = macoz_ui::rounded(dst.left as f32, dst.top as f32, w, h, radius) else {
        return;
    };
    let (sx, sy) = (w / src.width() as f32, h / src.height() as f32);
    let pattern = Pattern::new(
        src.as_ref(),
        SpreadMode::Pad,
        FilterQuality::Bilinear,
        1.0,
        Transform::from_row(sx, 0.0, 0.0, sy, dst.left as f32, dst.top as f32),
    );
    let paint = Paint {
        shader: pattern,
        anti_alias: true,
        ..Paint::default()
    };
    pm.fill_path(
        &path,
        &paint,
        FillRule::Winding,
        Transform::identity(),
        None,
    );
}

/// Draw an icon centred at (`cx`, `cy`), `size` pixels square.
pub fn draw_icon(pm: &mut Pixmap, icon: &Pixmap, cx: f32, cy: f32, size: f32) {
    let scale = size / icon.width() as f32;
    pm.draw_pixmap(
        0,
        0,
        icon.as_ref(),
        &tiny_skia::PixmapPaint {
            quality: FilterQuality::Bilinear,
            ..tiny_skia::PixmapPaint::default()
        },
        Transform::from_row(
            scale,
            0.0,
            0.0,
            scale,
            (cx - size / 2.0).round(),
            (cy - size / 2.0).round(),
        ),
        None,
    );
}

/// BGRA bytes for `UpdateLayeredWindow` from a premultiplied RGBA pixmap.
pub fn to_bgra(pm: &Pixmap, out: &mut Vec<u8>) {
    out.clear();
    out.extend_from_slice(pm.data());
    for px in out.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
}

/// An app icon from an executable path, ready to draw.
pub fn icon_for(exe: &str) -> Option<Pixmap> {
    let bmp = macoz_winapi::icons::styled_path(exe, 96).ok()?;
    to_pixmap(&Picture {
        rgba: bmp.rgba,
        width: bmp.width,
        height: bmp.height,
    })
}
