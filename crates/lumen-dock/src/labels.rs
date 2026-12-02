//! Hover labels: the item's name, rendered once per name and scale and cached as a pixmap.
//!
//! Text comes from fonts Windows already has (`knowledge.md` #27): Segoe UI Variable, then
//! Segoe UI; CJK, Korean, Indic and symbol fonts are loaded only when a name needs them.

use std::collections::HashMap;
use std::path::PathBuf;

use lumen_core::dock::{ItemKey, Metrics};
use lumen_core::text::Fonts;
use tiny_skia::{IntSize, Pixmap};
use tracing::warn;

const PRIMARY: &[&str] = &["SegUIVar.ttf", "segoeui.ttf"];
const FALLBACKS: &[&str] = &[
    "msyh.ttc",     // Chinese
    "YuGothM.ttc",  // Japanese
    "malgun.ttf",   // Korean
    "Nirmala.ttf",  // Indic
    "seguisym.ttf", // symbols
];

/// `%WINDIR%\Fonts`, read from the environment so this crate stays free of `unsafe`.
fn font_dir() -> PathBuf {
    let windir = std::env::var_os("WINDIR").unwrap_or_else(|| "C:\\Windows".into());
    PathBuf::from(windir).join("Fonts")
}

pub struct Labels {
    fonts: Fonts,
    /// Rendered text per item: the exact string it was drawn from and the pixmap.
    cache: HashMap<ItemKey, (String, Pixmap)>,
}

impl Labels {
    pub fn new() -> Self {
        let dir = font_dir();
        let paths = |names: &[&str]| names.iter().map(|n| dir.join(n)).collect::<Vec<_>>();
        let fonts = Fonts::load(&paths(PRIMARY), &paths(FALLBACKS));
        if fonts.is_empty() {
            warn!(dir = %dir.display(), "no UI font found; hover labels are off");
        }
        Self {
            fonts,
            cache: HashMap::new(),
        }
    }

    /// Text pixmaps depend on the scale; drop them when it changes.
    pub fn clear(&mut self) {
        self.cache.clear();
    }

    /// White text for `label`, premultiplied, in physical pixels; shortened with an
    /// ellipsis if the pill would be wider than `label_max_width`.
    pub fn get(&mut self, key: &ItemKey, label: &str, m: &Metrics, scale: f32) -> Option<&Pixmap> {
        let fresh = self.cache.get(key).is_some_and(|(text, _)| text == label);
        if !fresh {
            let size = m.label_font_size * scale;
            let max = (m.label_max_width - 2.0 * m.label_padding_x) * scale;
            let text = self.fonts.fit(label, size, max);
            let mask = self.fonts.render(&text, size)?;
            let data = mask.alpha.iter().flat_map(|&a| [a, a, a, a]).collect();
            let pixmap = Pixmap::from_vec(data, IntSize::from_wh(mask.width, mask.height)?)?;
            self.cache.insert(key.clone(), (label.to_string(), pixmap));
        }
        self.cache.get(key).map(|(_, p)| p)
    }
}
