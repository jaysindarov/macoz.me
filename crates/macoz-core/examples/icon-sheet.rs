//! Writes a contact sheet of Macoz's original icons (and a few made-up logos on tiles) to the
//! path given, for checking the artwork by eye: `cargo run -p macoz-core --example icon-sheet out.png`.

use macoz_core::icon_art::{self, Art};

fn blit(sheet: &mut [u8], sw: u32, x: u32, y: u32, icon: &icon_art::Rgba) {
    for iy in 0..icon.height {
        for ix in 0..icon.width {
            let s = ((iy * icon.width + ix) * 4) as usize;
            let d = (((y + iy) * sw + x + ix) * 4) as usize;
            let a = icon.data[s + 3] as u32;
            for c in 0..3 {
                let v = (icon.data[s + c] as u32 * a + sheet[d + c] as u32 * (255 - a)) / 255;
                sheet[d + c] = v as u8;
            }
        }
    }
}

/// A made-up logo: `kind` 0 = disc, 1 = plated square, 2 = ring with a bar.
fn fake_logo(kind: u32, colour: [u8; 3]) -> Vec<u8> {
    let n = 64u32;
    let mut v = vec![0u8; (n * n * 4) as usize];
    for y in 0..n {
        for x in 0..n {
            let (dx, dy) = (x as f32 - 31.5, y as f32 - 31.5);
            let d = (dx * dx + dy * dy).sqrt();
            let on = match kind {
                0 => d < 26.0,
                1 => true,
                _ => (d > 18.0 && d < 27.0) || (dx.abs() < 5.0 && dy.abs() < 20.0),
            };
            if on {
                let i = ((y * n + x) * 4) as usize;
                v[i..i + 3].copy_from_slice(&colour);
                v[i + 3] = 255;
            }
        }
    }
    v
}

fn main() {
    let out = std::env::args()
        .nth(1)
        .unwrap_or_else(|| "icon-sheet.png".into());
    let size = 128u32;
    let pad = 20u32;
    let cols = 8u32;
    let mut icons: Vec<icon_art::Rgba> = Art::ALL
        .iter()
        .chain([Art::Launchpad].iter())
        .filter_map(|a| icon_art::render(*a, size))
        .collect();
    for (k, c) in [
        (0, [0, 120, 215]),
        (2, [220, 60, 50]),
        (1, [30, 160, 90]),
        (0, [255, 180, 0]),
    ] {
        let logo = fake_logo(k, c);
        icons.extend(icon_art::on_tile(&logo, 64, 64, size));
    }
    let rows = (icons.len() as u32).div_ceil(cols);
    let cell = size + pad;
    let (w, h) = (cols * cell + pad, 2 * (rows * cell + pad));
    let mut sheet = vec![0u8; (w * h * 4) as usize];
    // Top half light, bottom half dark: icons must read on both.
    for y in 0..h {
        let c = if y < h / 2 {
            [236, 236, 240]
        } else {
            [36, 36, 42]
        };
        for x in 0..w {
            let i = ((y * w + x) * 4) as usize;
            sheet[i..i + 3].copy_from_slice(&c);
            sheet[i + 3] = 255;
        }
    }
    for half in 0..2 {
        for (i, icon) in icons.iter().enumerate() {
            let (c, r) = (i as u32 % cols, i as u32 / cols);
            blit(
                &mut sheet,
                w,
                pad + c * cell,
                half * (h / 2) + pad + r * cell,
                icon,
            );
        }
    }
    std::fs::write(&out, macoz_core::look::encode_png(&sheet, w, h)).expect("write");
    println!("{out}");
}
