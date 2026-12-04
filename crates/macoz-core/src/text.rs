//! One line of text to an alpha mask: what dock hover labels need, and no more.
//!
//! `ab_glyph` rasterises outlines from font files Windows already has (Macoz does not ship
//! a font yet; `knowledge.md` #27). There is no shaping: glyphs are placed one after another
//! with kerning, which is right for the Latin, Cyrillic and Greek names apps have, and
//! wrong for scripts that join or reorder (Arabic, Indic). Those wait for a shaper.
//!
//! Characters the primary font lacks come from fallback fonts, loaded only the first time
//! one is needed: CJK fonts are 15–20 MB each and most labels never need them.

use std::path::{Path, PathBuf};

use ab_glyph::{point, Font, FontVec, GlyphId, PxScale, ScaleFont};

/// Coverage of one rendered line: `alpha[y * width + x]`, 0 = empty, 255 = solid.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TextMask {
    pub width: u32,
    pub height: u32,
    pub alpha: Vec<u8>,
}

const ELLIPSIS: char = '\u{2026}';

pub struct Fonts {
    faces: Vec<FontVec>,
    fallback_paths: Vec<PathBuf>,
    fallbacks_loaded: bool,
}

fn load_face(path: &Path) -> Option<FontVec> {
    let data = std::fs::read(path).ok()?;
    // Collections (.ttc) hold several faces; the first is the regular one.
    FontVec::try_from_vec_and_index(data, 0).ok()
}

const SYSTEM_PRIMARY: &[&str] = &["SegUIVar.ttf", "segoeui.ttf"];
const SYSTEM_FALLBACKS: &[&str] = &[
    "msyh.ttc",     // Chinese
    "YuGothM.ttc",  // Japanese
    "malgun.ttf",   // Korean
    "Nirmala.ttf",  // Indic
    "seguisym.ttf", // symbols
];

impl Fonts {
    /// Windows' own UI fonts from `%WINDIR%\\Fonts`: Segoe UI Variable, then Segoe UI, with
    /// CJK, Korean, Indic and symbol fonts loaded only when a character needs them.
    pub fn load_system() -> Self {
        let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
        let dir = PathBuf::from(windir).join("Fonts");
        let paths = |names: &[&str]| names.iter().map(|n| dir.join(n)).collect::<Vec<_>>();
        Self::load(&paths(SYSTEM_PRIMARY), &paths(SYSTEM_FALLBACKS))
    }

    /// The first of `primary` that loads becomes the main font; `fallbacks` are kept as
    /// paths until a character needs them. Paths that do not exist are skipped.
    pub fn load(primary: &[PathBuf], fallbacks: &[PathBuf]) -> Self {
        let faces = primary
            .iter()
            .find_map(|p| load_face(p))
            .into_iter()
            .collect();
        Self {
            faces,
            fallback_paths: fallbacks.to_vec(),
            fallbacks_loaded: false,
        }
    }

    /// No usable font was found: labels cannot be drawn.
    pub fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Which face draws `c`: the first that has it, else the primary (its "missing" box).
    fn face_for(&mut self, c: char) -> usize {
        if let Some(i) = self.faces.iter().position(|f| f.glyph_id(c) != GlyphId(0)) {
            return i;
        }
        if !self.fallbacks_loaded && !c.is_whitespace() {
            self.fallbacks_loaded = true;
            let loaded: Vec<FontVec> = self
                .fallback_paths
                .iter()
                .filter_map(|p| load_face(p))
                .collect();
            self.faces.extend(loaded);
            if let Some(i) = self.faces.iter().position(|f| f.glyph_id(c) != GlyphId(0)) {
                return i;
            }
        }
        0
    }

    /// `size` is the font size in pixels, as in CSS: the em square is `size` tall.
    fn scale(face: &FontVec, size: f32) -> PxScale {
        let em = face.units_per_em().unwrap_or(1000.0);
        PxScale::from(size * face.height_unscaled() / em)
    }

    /// Glyphs of `text` with their x positions, and the advance of the whole run.
    fn place(&mut self, text: &str, size: f32) -> (Vec<(usize, GlyphId, f32)>, f32) {
        let mut placed = Vec::new();
        let mut x = 0.0;
        let mut prev: Option<(usize, GlyphId)> = None;
        for c in text.chars() {
            let fi = self.face_for(c);
            let face = &self.faces[fi];
            let scaled = face.as_scaled(Self::scale(face, size));
            let id = face.glyph_id(c);
            if let Some((pfi, pid)) = prev {
                if pfi == fi {
                    x += scaled.kern(pid, id);
                }
            }
            placed.push((fi, id, x));
            x += scaled.h_advance(id);
            prev = Some((fi, id));
        }
        (placed, x)
    }

    /// Width `text` would take, in pixels.
    pub fn measure(&mut self, text: &str, size: f32) -> f32 {
        if self.is_empty() {
            return 0.0;
        }
        self.place(text, size).1
    }

    /// `text` shortened with an ellipsis until it fits `max_width` (unchanged if it fits).
    pub fn fit(&mut self, text: &str, size: f32, max_width: f32) -> String {
        if self.measure(text, size) <= max_width {
            return text.to_string();
        }
        let chars: Vec<char> = text.chars().collect();
        for keep in (0..chars.len()).rev() {
            let mut s: String = chars[..keep]
                .iter()
                .collect::<String>()
                .trim_end()
                .to_string();
            s.push(ELLIPSIS);
            if self.measure(&s, size) <= max_width {
                return s;
            }
        }
        ELLIPSIS.to_string()
    }

    /// Render one line. The mask is as wide as the text's advance and as tall as the
    /// primary font's ascent + descent, with the baseline at the ascent, so masks of
    /// different strings line up when drawn at the same y.
    pub fn render(&mut self, text: &str, size: f32) -> Option<TextMask> {
        if self.is_empty() {
            return None;
        }
        let (placed, advance) = self.place(text, size);
        let primary = self.faces[0].as_scaled(Self::scale(&self.faces[0], size));
        let ascent = primary.ascent();
        let width = advance.ceil().max(1.0) as u32;
        let height = (ascent - primary.descent()).ceil().max(1.0) as u32;
        let mut alpha = vec![0u8; (width * height) as usize];

        for (fi, id, x) in placed {
            let face = &self.faces[fi];
            let glyph = id.with_scale_and_position(Self::scale(face, size), point(x, ascent));
            let Some(outlined) = face.outline_glyph(glyph) else {
                continue; // spaces have no outline
            };
            let bounds = outlined.px_bounds();
            outlined.draw(|gx, gy, coverage| {
                let px = bounds.min.x as i32 + gx as i32;
                let py = bounds.min.y as i32 + gy as i32;
                if px < 0 || py < 0 || px >= width as i32 || py >= height as i32 {
                    return;
                }
                let i = (py as u32 * width + px as u32) as usize;
                let v = (coverage.clamp(0.0, 1.0) * 255.0).round() as u8;
                alpha[i] = alpha[i].max(v);
            });
        }
        Some(TextMask {
            width,
            height,
            alpha,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A font every dev Mac has; the tests skip where it is missing (CI on Linux).
    fn host_fonts() -> Option<Fonts> {
        let path = PathBuf::from("/System/Library/Fonts/Supplemental/Arial.ttf");
        let unicode = PathBuf::from("/System/Library/Fonts/Supplemental/Arial Unicode.ttf");
        let fonts = Fonts::load(&[PathBuf::from("/nonexistent.ttf"), path], &[unicode]);
        (!fonts.is_empty()).then_some(fonts)
    }

    #[test]
    fn no_fonts_draws_nothing() {
        let mut fonts = Fonts::load(&[PathBuf::from("/nonexistent.ttf")], &[]);
        assert!(fonts.is_empty());
        assert_eq!(fonts.render("Settings", 13.0), None);
        assert_eq!(fonts.measure("Settings", 13.0), 0.0);
    }

    #[test]
    fn renders_ink_inside_the_mask() {
        let Some(mut fonts) = host_fonts() else {
            return;
        };
        let mask = fonts.render("File Explorer", 13.0).unwrap();
        assert_eq!(mask.alpha.len(), (mask.width * mask.height) as usize);
        assert!((60..110).contains(&mask.width), "width {}", mask.width);
        assert!((12..20).contains(&mask.height), "height {}", mask.height);
        assert!(mask.alpha.iter().filter(|&&a| a > 128).count() > 100);
    }

    #[test]
    fn longer_text_is_wider_and_size_scales() {
        let Some(mut fonts) = host_fonts() else {
            return;
        };
        let short = fonts.measure("Mail", 13.0);
        let long = fonts.measure("Mail and Calendar", 13.0);
        assert!(long > short * 2.0);
        let double = fonts.measure("Mail", 26.0);
        assert!((double - 2.0 * short).abs() < 1.0);
    }

    #[test]
    fn fit_shortens_with_an_ellipsis() {
        let Some(mut fonts) = host_fonts() else {
            return;
        };
        let name = "ARM64 Native Tools Command Prompt for VS 2022";
        assert_eq!(fonts.fit("Notepad", 13.0, 200.0), "Notepad");
        let fitted = fonts.fit(name, 13.0, 120.0);
        assert!(fitted.ends_with(ELLIPSIS));
        assert!(fitted.len() < name.len());
        assert!(fonts.measure(&fitted, 13.0) <= 120.0);
        assert!(
            !fitted.contains(" \u{2026}"),
            "trailing space kept: {fitted:?}"
        );
    }

    #[test]
    fn missing_characters_come_from_a_fallback() {
        let Some(mut fonts) = host_fonts() else {
            return;
        };
        // Arial has no CJK; the fallback does. Fallbacks load only when needed.
        assert_eq!(fonts.faces.len(), 1);
        fonts.render("Notes", 13.0).unwrap();
        assert_eq!(fonts.faces.len(), 1);
        let mask = fonts.render("\u{8BBE}\u{7F6E}", 13.0).unwrap(); // "Settings" in Chinese
        assert_eq!(fonts.faces.len(), 2);
        assert!(mask.alpha.iter().filter(|&&a| a > 128).count() > 30);
    }
}
