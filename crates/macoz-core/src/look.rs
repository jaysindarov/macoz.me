//! Macoz's own look for Windows: cursors, sounds, wallpaper, and the registry writes that make
//! Windows use them and the chosen theme (`plan.md` Phase 6). Everything here is pure: assets are
//! generated from code (no Apple files, no third-party art) and the writes are returned as data
//! for `macoz-winapi` to record in the restore ledger and perform.

use crate::restore::RegData;
use crate::theme;

/// One value to write under `HKEY_CURRENT_USER`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Write {
    /// Restore-ledger id, stable across runs (`look.theme.AppsUseLightTheme`).
    pub id: String,
    pub key: String,
    pub value: String,
    pub data: RegData,
}

const PERSONALIZE: &str = r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize";
const ACCENT: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\Accent";
const DWM: &str = r"Software\Microsoft\Windows\DWM";

fn w(group: &str, key: &str, value: &str, data: RegData) -> Write {
    let tag = if value.is_empty() { "default" } else { value };
    let id_key = key.rsplit('\\').next().unwrap_or(key);
    Write {
        id: format!("look.{group}.{id_key}.{tag}"),
        key: key.into(),
        value: value.into(),
        data,
    }
}

/// Dark or light apps and taskbar, and optionally an accent colour, the way Windows' own
/// Personalization settings write them.
pub fn theme_writes(dark: bool, accent: Option<(u8, u8, u8)>) -> Vec<Write> {
    let light = u32::from(!dark);
    let mut out = vec![
        w(
            "theme",
            PERSONALIZE,
            "AppsUseLightTheme",
            RegData::Dword(light),
        ),
        w(
            "theme",
            PERSONALIZE,
            "SystemUsesLightTheme",
            RegData::Dword(light),
        ),
    ];
    if let Some(rgb) = accent {
        let abgr = theme::abgr(rgb);
        let argb = 0xFF00_0000 | u32::from(rgb.0) << 16 | u32::from(rgb.1) << 8 | u32::from(rgb.2);
        out.extend([
            w("theme", ACCENT, "AccentColorMenu", RegData::Dword(abgr)),
            w("theme", ACCENT, "StartColorMenu", RegData::Dword(abgr)),
            w(
                "theme",
                ACCENT,
                "AccentPalette",
                RegData::Binary(theme::accent_palette(rgb).to_vec()),
            ),
            w("theme", DWM, "AccentColor", RegData::Dword(abgr)),
            w("theme", DWM, "ColorizationColor", RegData::Dword(argb)),
            w("theme", DWM, "ColorizationAfterglow", RegData::Dword(argb)),
        ]);
    }
    out
}

/// Point the arrow, link hand and text cursors at our files in `dir`.
pub fn cursor_writes(dir: &str) -> Vec<Write> {
    let key = r"Control Panel\Cursors";
    [
        ("Arrow", "arrow.cur"),
        ("Hand", "hand.cur"),
        ("IBeam", "ibeam.cur"),
    ]
    .into_iter()
    .map(|(name, file)| w("cursor", key, name, RegData::Text(format!(r"{dir}\{file}"))))
    .collect()
}

/// Sound events and the file each uses.
pub const SOUNDS: [(&str, &str); 5] = [
    (".Default", "default.wav"),
    ("SystemAsterisk", "asterisk.wav"),
    ("SystemExclamation", "exclamation.wav"),
    ("Notification.Default", "notify.wav"),
    ("MailBeep", "mail.wav"),
];

pub fn sound_writes(dir: &str) -> Vec<Write> {
    SOUNDS
        .iter()
        .map(|(event, file)| {
            let key = format!(r"AppEvents\Schemes\Apps\.Default\{event}\.Current");
            let mut wr = w("sound", &key, "", RegData::Text(format!(r"{dir}\{file}")));
            wr.id = format!("look.sound.{event}");
            wr
        })
        .collect()
}

pub fn wallpaper_writes(path: &str) -> Vec<Write> {
    let key = r"Control Panel\Desktop";
    vec![
        w("wallpaper", key, "WallPaper", RegData::Text(path.into())),
        w(
            "wallpaper",
            key,
            "WallpaperStyle",
            RegData::Text("10".into()),
        ),
        w("wallpaper", key, "TileWallpaper", RegData::Text("0".into())),
    ]
}

/// The Recycle Bin's icon as Explorer shows it (desktop, navigation pane), per user. The same
/// key Windows' own "Desktop icon settings > Change Icon" writes.
const RECYCLE_BIN_ICON: &str = r"Software\Microsoft\Windows\CurrentVersion\Explorer\CLSID\{645FF040-5081-101B-9F08-00AA002F954E}\DefaultIcon";

/// The icon files [`icon_files`] makes. The number changes with the artwork, so Explorer's icon
/// cache (keyed by path) picks up new art.
pub const TRASH_EMPTY_ICO: &str = "trash-empty-1.ico";
pub const TRASH_FULL_ICO: &str = "trash-full-1.ico";

/// Point Windows' own Recycle Bin icon, empty and full, at Macoz's Trash in `dir`.
pub fn icon_writes(dir: &str) -> Vec<Write> {
    let empty = RegData::Text(format!(r"{dir}\{TRASH_EMPTY_ICO},0"));
    let full = RegData::Text(format!(r"{dir}\{TRASH_FULL_ICO},0"));
    vec![
        w("icons", RECYCLE_BIN_ICON, "", empty.clone()),
        w("icons", RECYCLE_BIN_ICON, "empty", empty),
        w("icons", RECYCLE_BIN_ICON, "full", full),
    ]
}

/// Sizes in each `.ico`: what Explorer asks for from small icons to extra large, at 100–200 %.
const ICO_SIZES: [u32; 10] = [16, 20, 24, 32, 40, 48, 64, 96, 128, 256];

/// One piece of Macoz artwork as an `.ico` file at every size Explorer asks for.
fn art_ico(art: crate::icon_art::Art) -> Vec<u8> {
    let images: Vec<(u32, Vec<u8>)> = ICO_SIZES
        .iter()
        .filter_map(|&n| crate::icon_art::render(art, n).map(|r| (n, encode_png(&r.data, n, n))))
        .collect();
    ico_from_pngs(&images)
}

/// The Trash icons for Windows, as `.ico` files (name, bytes).
pub fn icon_files() -> Vec<(&'static str, Vec<u8>)> {
    use crate::icon_art::Art;
    vec![
        (TRASH_EMPTY_ICO, art_ico(Art::Trash { full: false })),
        (TRASH_FULL_ICO, art_ico(Art::Trash { full: true })),
    ]
}

// ---- machine-wide folder icons (opt-in, administrator) ------------------------------------

/// Under `HKEY_LOCAL_MACHINE`: Windows' replacements for its stock shell icons. Value `3` is the
/// closed folder, `4` the open one. The only place Windows takes a generic folder icon from; the
/// same names under `HKEY_CURRENT_USER` are ignored (tested on Windows 11, `knowledge.md` #50).
pub const SHELL_ICONS_KEY: &str = r"SOFTWARE\Microsoft\Windows\CurrentVersion\Explorer\Shell Icons";
/// The stock icons Macoz replaces: closed and open folder.
pub const FOLDER_SHELL_ICONS: [&str; 2] = ["3", "4"];
/// The folder icon file, in `%ProgramData%\Macoz\icons` so every account can read it. The number
/// changes with the artwork (Explorer caches icons by path).
pub const FOLDER_ICO: &str = "folder-1.ico";
/// What the values held before Macoz wrote them, kept next to the icon so whoever turns the
/// setting off (any administrator, the uninstaller, `macoz-restore`) can put them back.
pub const FOLDER_RECORD: &str = "folder-icons-previous.json";

/// The folder icon for Windows, as an `.ico` file.
pub fn folder_ico() -> Vec<u8> {
    art_ico(crate::icon_art::Art::Folder(
        crate::icon_art::FolderKind::Plain,
    ))
}

/// The machine-wide values before Macoz changed them: `None` means the value did not exist.
#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct FolderIconsRecord {
    pub previous: Vec<(String, Option<String>)>,
}

/// The value Macoz writes for the folder icon at `ico`.
pub fn folder_icon_value(ico: &str) -> String {
    format!("{ico},0")
}

/// An `.ico` file holding square 32-bit PNG images (Windows Vista and later read PNG-in-ICO).
pub fn ico_from_pngs(images: &[(u32, Vec<u8>)]) -> Vec<u8> {
    let count = images.len() as u16;
    let mut out = vec![0, 0, 1, 0]; // reserved, type 1 = icon
    out.extend(count.to_le_bytes());
    let mut offset = 6 + 16 * images.len() as u32;
    for (size, png) in images {
        let side = if *size >= 256 { 0 } else { *size as u8 }; // 0 means 256
        out.extend([side, side, 0, 0]); // width, height, colours, reserved
        out.extend(1u16.to_le_bytes()); // planes
        out.extend(32u16.to_le_bytes()); // bits per pixel
        out.extend((png.len() as u32).to_le_bytes());
        out.extend(offset.to_le_bytes());
        offset += png.len() as u32;
    }
    for (_, png) in images {
        out.extend(png);
    }
    out
}

// ---- generated assets -----------------------------------------------------------------------

/// A `.cur` file holding one 32-bit PNG image (Windows Vista and later read PNG-in-CUR).
pub fn cur_from_png(png: &[u8], size: u32, hot_x: u16, hot_y: u16) -> Vec<u8> {
    let mut out = Vec::with_capacity(22 + png.len());
    out.extend([0, 0, 2, 0, 1, 0]); // reserved, type 2 = cursor, one image
    out.push(size as u8); // width (0 would mean 256)
    out.push(size as u8);
    out.extend([0, 0]); // colours, reserved
    out.extend(hot_x.to_le_bytes());
    out.extend(hot_y.to_le_bytes());
    out.extend((png.len() as u32).to_le_bytes());
    out.extend(22u32.to_le_bytes()); // offset of the image
    out.extend(png);
    out
}

pub fn encode_png(rgba: &[u8], w: u32, h: u32) -> Vec<u8> {
    let mut out = Vec::new();
    let mut enc = png::Encoder::new(&mut out, w, h);
    enc.set_color(png::ColorType::Rgba);
    enc.set_depth(png::BitDepth::Eight);
    if let Ok(mut writer) = enc.write_header() {
        let _ = writer.write_image_data(rgba);
    }
    out
}

/// Fill polygons with 4x4 supersampling.
struct Canvas {
    size: u32,
    px: Vec<u8>,
}

impl Canvas {
    fn new(size: u32) -> Self {
        Self {
            size,
            px: vec![0; (size * size * 4) as usize],
        }
    }

    fn polygon(&mut self, pts: &[(f32, f32)], rgba: [u8; 4]) {
        let n = pts.len();
        for y in 0..self.size {
            for x in 0..self.size {
                let mut hit = 0;
                for sy in 0..4 {
                    for sx in 0..4 {
                        let (fx, fy) = (
                            x as f32 + (sx as f32 + 0.5) / 4.0,
                            y as f32 + (sy as f32 + 0.5) / 4.0,
                        );
                        let mut inside = false;
                        let mut j = n - 1;
                        for i in 0..n {
                            let (xi, yi) = pts[i];
                            let (xj, yj) = pts[j];
                            if (yi > fy) != (yj > fy) && fx < (xj - xi) * (fy - yi) / (yj - yi) + xi
                            {
                                inside = !inside;
                            }
                            j = i;
                        }
                        hit += u32::from(inside);
                    }
                }
                if hit == 0 {
                    continue;
                }
                let a = (u32::from(rgba[3]) * hit / 16) as f32 / 255.0;
                let o = ((y * self.size + x) * 4) as usize;
                for c in 0..3 {
                    let under =
                        f32::from(self.px[o + c]) * f32::from(self.px[o + 3]) / 255.0 * (1.0 - a);
                    self.px[o + c] = (f32::from(rgba[c]) * a + under).min(255.0) as u8;
                }
                let ua = f32::from(self.px[o + 3]) / 255.0;
                self.px[o + 3] = ((a + ua * (1.0 - a)) * 255.0) as u8;
                // Straighten colour: the blend above kept it premultiplied by the new alpha.
                if self.px[o + 3] > 0 {
                    let na = f32::from(self.px[o + 3]) / 255.0;
                    for c in 0..3 {
                        self.px[o + c] = (f32::from(self.px[o + c]) / na).min(255.0) as u8;
                    }
                }
            }
        }
    }
}

fn grow(pts: &[(f32, f32)], by: f32) -> Vec<(f32, f32)> {
    let n = pts.len() as f32;
    let (cx, cy) = (
        pts.iter().map(|p| p.0).sum::<f32>() / n,
        pts.iter().map(|p| p.1).sum::<f32>() / n,
    );
    pts.iter()
        .map(|&(x, y)| {
            let (dx, dy) = (x - cx, y - cy);
            let len = (dx * dx + dy * dy).sqrt().max(0.001);
            (x + dx / len * by, y + dy / len * by)
        })
        .collect()
}

/// Our three cursors as `.cur` bytes at `size` pixels (32 is Windows' default).
pub fn cursor_files(size: u32) -> [(&'static str, Vec<u8>); 3] {
    let s = size as f32 / 32.0;
    let sc =
        |p: &[(f32, f32)]| -> Vec<(f32, f32)> { p.iter().map(|&(x, y)| (x * s, y * s)).collect() };
    let arrow = sc(&[
        (3.0, 2.0),
        (3.0, 24.0),
        (9.0, 18.5),
        (13.5, 28.0),
        (18.0, 26.0),
        (13.8, 17.0),
        (21.5, 17.0),
    ]);
    let mut c = Canvas::new(size);
    c.polygon(&grow(&arrow, 1.6 * s), [20, 20, 22, 255]);
    c.polygon(&arrow, [250, 250, 252, 255]);
    let arrow_png = encode_png(&c.px, size, size);

    let hand_outline = sc(&[
        (11.0, 2.0),
        (11.0, 15.0),
        (6.0, 12.0),
        (3.0, 15.0),
        (10.0, 27.0),
        (24.0, 27.0),
        (27.0, 17.0),
        (27.0, 11.0),
        (23.0, 11.0),
        (23.0, 9.0),
        (19.0, 9.0),
        (19.0, 7.0),
        (15.0, 7.0),
        (15.0, 2.0),
    ]);
    let mut c = Canvas::new(size);
    c.polygon(&grow(&hand_outline, 1.5 * s), [20, 20, 22, 255]);
    c.polygon(&hand_outline, [250, 250, 252, 255]);
    let hand_png = encode_png(&c.px, size, size);

    let bar = sc(&[(14.0, 4.0), (18.0, 4.0), (18.0, 28.0), (14.0, 28.0)]);
    let top = sc(&[(10.0, 3.0), (22.0, 3.0), (22.0, 6.0), (10.0, 6.0)]);
    let bottom = sc(&[(10.0, 26.0), (22.0, 26.0), (22.0, 29.0), (10.0, 29.0)]);
    let mut c = Canvas::new(size);
    for shape in [&bar, &top, &bottom] {
        c.polygon(&grow(shape, 1.0 * s), [250, 250, 252, 255]);
    }
    for shape in [&bar, &top, &bottom] {
        c.polygon(shape, [20, 20, 22, 255]);
    }
    let ibeam_png = encode_png(&c.px, size, size);

    let hx = |v: f32| (v * s) as u16;
    [
        (
            "arrow.cur",
            cur_from_png(&arrow_png, size, hx(3.0), hx(2.0)),
        ),
        ("hand.cur", cur_from_png(&hand_png, size, hx(12.0), hx(2.0))),
        (
            "ibeam.cur",
            cur_from_png(&ibeam_png, size, hx(16.0), hx(16.0)),
        ),
    ]
}

/// A short mono 16-bit 44.1 kHz WAV: a decaying pair of sine partials, soft attack.
pub fn chime(freq: f32, second: f32, millis: u32, volume: f32) -> Vec<u8> {
    const RATE: u32 = 44_100;
    let n = RATE * millis / 1000;
    let mut data = Vec::with_capacity(n as usize * 2);
    for i in 0..n {
        let t = i as f32 / RATE as f32;
        let attack = (t / 0.008).min(1.0);
        let decay = (-t * 9.0).exp();
        let v = ((t * freq * std::f32::consts::TAU).sin() * 0.7
            + (t * second * std::f32::consts::TAU).sin() * 0.3)
            * attack
            * decay
            * volume;
        data.extend(((v * 32767.0) as i16).to_le_bytes());
    }
    let mut out = Vec::with_capacity(44 + data.len());
    out.extend(b"RIFF");
    out.extend((36 + data.len() as u32).to_le_bytes());
    out.extend(b"WAVEfmt ");
    out.extend(16u32.to_le_bytes());
    out.extend(1u16.to_le_bytes()); // PCM
    out.extend(1u16.to_le_bytes()); // mono
    out.extend(RATE.to_le_bytes());
    out.extend((RATE * 2).to_le_bytes());
    out.extend(2u16.to_le_bytes());
    out.extend(16u16.to_le_bytes());
    out.extend(b"data");
    out.extend((data.len() as u32).to_le_bytes());
    out.extend(data);
    out
}

/// The five sound files, by name.
pub fn sound_files() -> [(&'static str, Vec<u8>); 5] {
    [
        ("default.wav", chime(880.0, 1320.0, 260, 0.35)),
        ("asterisk.wav", chime(784.0, 1175.0, 320, 0.4)),
        ("exclamation.wav", chime(523.0, 784.0, 380, 0.45)),
        ("notify.wav", chime(988.0, 1480.0, 420, 0.4)),
        ("mail.wav", chime(659.0, 988.0, 450, 0.4)),
    ]
}

/// Our wallpaper: a deep blue-to-violet vertical gradient with two soft glows. RGBA, `w * h`.
pub fn wallpaper(w: u32, h: u32) -> Vec<u8> {
    let mut px = vec![255u8; (w * h * 4) as usize];
    let glow = |x: f32, y: f32, cx: f32, cy: f32, r: f32| -> f32 {
        let d = ((x - cx).powi(2) + (y - cy).powi(2)).sqrt() / r;
        (1.0 - d).max(0.0).powi(2)
    };
    for y in 0..h {
        let v = y as f32 / h as f32;
        for x in 0..w {
            let u = x as f32 / w as f32;
            let base = [10.0 + 22.0 * v, 14.0 + 10.0 * v, 40.0 + 40.0 * v];
            let g1 = glow(u, v, 0.25, 0.3, 0.55) * 0.55;
            let g2 = glow(u, v, 0.8, 0.75, 0.5) * 0.45;
            let o = ((y * w + x) * 4) as usize;
            px[o] = (base[0] + 90.0 * g1 + 150.0 * g2).min(255.0) as u8;
            px[o + 1] = (base[1] + 70.0 * g1 + 60.0 * g2).min(255.0) as u8;
            px[o + 2] = (base[2] + 190.0 * g1 + 150.0 * g2).min(255.0) as u8;
        }
    }
    px
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_writes_follow_the_mode() {
        let dark = theme_writes(true, None);
        assert!(dark.iter().all(|x| x.data == RegData::Dword(0)));
        assert_eq!(dark.len(), 2);
        let light = theme_writes(false, Some((10, 132, 255)));
        assert_eq!(light[0].data, RegData::Dword(1));
        assert!(light.iter().any(|x| x.value == "AccentPalette"
            && matches!(&x.data, RegData::Binary(b) if b.len() == 32)));
        assert!(light
            .iter()
            .any(|x| x.value == "AccentColor" && x.data == RegData::Dword(0xFFFF_840A)));
    }

    #[test]
    fn ids_are_unique() {
        let mut all = theme_writes(true, Some((1, 2, 3)));
        all.extend(cursor_writes(r"C:\x"));
        all.extend(sound_writes(r"C:\x"));
        all.extend(wallpaper_writes(r"C:\x\w.png"));
        all.extend(icon_writes(r"C:\x"));
        for (i, a) in all.iter().enumerate() {
            assert!(
                all[i + 1..].iter().all(|b| b.id != a.id),
                "{} repeats",
                a.id
            );
        }
    }

    #[test]
    fn cursors_are_valid_cur_files_with_png_inside() {
        for (name, bytes) in cursor_files(32) {
            assert_eq!(&bytes[..6], &[0, 0, 2, 0, 1, 0], "{name}");
            let len = u32::from_le_bytes(bytes[14..18].try_into().unwrap()) as usize;
            let off = u32::from_le_bytes(bytes[18..22].try_into().unwrap()) as usize;
            assert_eq!(off + len, bytes.len());
            let dec = png::Decoder::new(&bytes[off..]);
            let mut reader = dec.read_info().unwrap();
            let mut buf = vec![0; reader.output_buffer_size()];
            let info = reader.next_frame(&mut buf).unwrap();
            assert_eq!((info.width, info.height), (32, 32));
            // Something is drawn, and the corners are clear.
            assert!(buf.chunks_exact(4).any(|p| p[3] == 255), "{name} is empty");
            assert_eq!(buf[3], 0, "{name} top-left corner should be transparent");
        }
    }

    #[test]
    fn trash_icons_are_valid_ico_files() {
        for (name, bytes) in icon_files() {
            assert_eq!(&bytes[..4], &[0, 0, 1, 0], "{name}");
            let count = u16::from_le_bytes([bytes[4], bytes[5]]) as usize;
            assert_eq!(count, ICO_SIZES.len(), "{name}");
            for i in 0..count {
                let e = &bytes[6 + 16 * i..6 + 16 * (i + 1)];
                let len = u32::from_le_bytes(e[8..12].try_into().unwrap()) as usize;
                let off = u32::from_le_bytes(e[12..16].try_into().unwrap()) as usize;
                assert!(off + len <= bytes.len());
                assert_eq!(&bytes[off..off + 4], b"\x89PNG", "{name} image {i}");
            }
            // The last entry is 256 px, written as 0.
            let last = 6 + 16 * (count - 1);
            assert_eq!(bytes[last], 0);
        }
    }

    #[test]
    fn folder_icon_is_a_full_ico_and_the_record_round_trips() {
        let ico = folder_ico();
        assert_eq!(&ico[..4], &[0, 0, 1, 0]);
        assert_eq!(
            u16::from_le_bytes([ico[4], ico[5]]) as usize,
            ICO_SIZES.len()
        );
        let rec = FolderIconsRecord {
            previous: vec![("3".into(), None), ("4".into(), Some(r"C:\x.ico,0".into()))],
        };
        let json = serde_json::to_string(&rec).unwrap();
        assert_eq!(
            serde_json::from_str::<FolderIconsRecord>(&json).unwrap(),
            rec
        );
        assert_eq!(folder_icon_value(r"C:\i\f.ico"), r"C:\i\f.ico,0");
    }

    #[test]
    fn recycle_bin_icon_points_at_both_states() {
        let ws = icon_writes(r"C:\look");
        assert_eq!(ws.len(), 3);
        assert!(ws.iter().all(|x| x.key.ends_with(r"}\DefaultIcon")));
        assert!(ws.iter().any(|x| x.value == "full"
            && x.data == RegData::Text(format!(r"C:\look\{TRASH_FULL_ICO},0"))));
        assert!(ws.iter().any(|x| x.value.is_empty()
            && x.data == RegData::Text(format!(r"C:\look\{TRASH_EMPTY_ICO},0"))));
    }

    #[test]
    fn arrow_hotspot_is_at_its_tip() {
        let (_, arrow) = &cursor_files(32)[0];
        assert_eq!(
            (
                u16::from_le_bytes([arrow[10], arrow[11]]),
                u16::from_le_bytes([arrow[12], arrow[13]])
            ),
            (3, 2)
        );
    }

    #[test]
    fn wavs_have_a_correct_header_and_decay() {
        for (name, wav) in sound_files() {
            assert_eq!(&wav[..4], b"RIFF", "{name}");
            let data_len = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
            assert_eq!(wav.len(), 44 + data_len);
            let first = i16::from_le_bytes([wav[46], wav[47]]).unsigned_abs();
            let tail = i16::from_le_bytes([wav[wav.len() - 2], wav[wav.len() - 1]]).unsigned_abs();
            assert!(
                first < 4000 && tail < 800,
                "{name} should start and end quietly"
            );
            assert!(
                wav[44..]
                    .chunks_exact(2)
                    .any(|c| i16::from_le_bytes([c[0], c[1]]).unsigned_abs() > 3000),
                "{name} is silent"
            );
        }
    }

    #[test]
    fn wallpaper_is_opaque_and_not_flat() {
        let px = wallpaper(64, 36);
        assert_eq!(px.len(), 64 * 36 * 4);
        assert!(px.chunks_exact(4).all(|p| p[3] == 255));
        assert_ne!(&px[..3], &px[px.len() - 4..px.len() - 1]);
    }
}
