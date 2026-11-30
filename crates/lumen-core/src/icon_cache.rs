//! On-disk icon cache — `plan.md` Phase 1.
//!
//! Extracting an icon costs a COM round trip and a GDI blit. The dock shows dozens at
//! once and must be up in under 1.5 s from login (`knowledge.md` §10), so icons are
//! decoded once and kept as PNGs under `%APPDATA%\Lumen\cache\icons`.
//!
//! **Invalidation is deliberately dumb.** Keying on a file's mtime does not work for
//! packaged apps, which have no single file, so entries carry a cache-format version and
//! a timestamp and expire after `MAX_AGE`. An app that changes its icon mid-cycle keeps
//! the old one until then, or until something calls `invalidate`. That is the right
//! trade: a stale icon for a few days costs nothing, re-extracting every icon on every
//! launch costs the cold-start budget.

use std::path::{Path, PathBuf};
use std::time::Duration;

use anyhow::{Context, Result};

use crate::paths;

/// Bump when the stored format changes; old entries are then ignored and overwritten.
const CACHE_VERSION: u32 = 1;
/// How long an entry is trusted.
const MAX_AGE: Duration = Duration::from_secs(60 * 60 * 24 * 30);

/// A decoded icon: straight RGBA8, top-down, `width * height * 4` bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct CachedIcon {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for CachedIcon {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CachedIcon")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

pub struct IconCache {
    dir: PathBuf,
}

impl IconCache {
    /// Open the real cache under `%APPDATA%\Lumen\cache\icons`.
    pub fn open() -> Result<Self> {
        let dir = paths::data_dir()?.join("cache").join("icons");
        Self::in_dir(dir)
    }

    /// Open a cache in a specific directory. Used by tests.
    pub fn in_dir(dir: impl Into<PathBuf>) -> Result<Self> {
        let dir = dir.into();
        std::fs::create_dir_all(&dir).with_context(|| format!("creating {}", dir.display()))?;
        Ok(Self { dir })
    }

    /// Look up an icon. Returns `None` when it is missing, expired, or unreadable —
    /// never an error, because every miss is just "extract it again".
    pub fn get(&self, key: &str, size: u32) -> Option<CachedIcon> {
        let path = self.path_for(key, size);
        let age = std::fs::metadata(&path)
            .ok()?
            .modified()
            .ok()?
            .elapsed()
            .unwrap_or(Duration::ZERO);
        if age > MAX_AGE {
            return None;
        }
        decode(&path).ok()
    }

    /// Store an icon, replacing any existing entry.
    pub fn put(&self, key: &str, size: u32, icon: &CachedIcon) -> Result<()> {
        let path = self.path_for(key, size);
        encode(&path, icon).with_context(|| format!("writing {}", path.display()))
    }

    /// Forget every size cached for one app.
    pub fn invalidate(&self, key: &str) -> Result<()> {
        let prefix = format!("{CACHE_VERSION}-{}", hash(key));
        for entry in std::fs::read_dir(&self.dir)?.flatten() {
            if entry.file_name().to_string_lossy().starts_with(&prefix) {
                let _ = std::fs::remove_file(entry.path());
            }
        }
        Ok(())
    }

    /// Empty the cache. Offered in Settings for when an icon looks wrong.
    pub fn clear(&self) -> Result<()> {
        for entry in std::fs::read_dir(&self.dir)?.flatten() {
            let _ = std::fs::remove_file(entry.path());
        }
        Ok(())
    }

    pub fn entry_count(&self) -> usize {
        std::fs::read_dir(&self.dir)
            .map(|d| d.flatten().count())
            .unwrap_or(0)
    }

    fn path_for(&self, key: &str, size: u32) -> PathBuf {
        // AppUserModelIDs contain backslashes, exclamation marks and spaces, so the file
        // name is a hash rather than the id itself.
        self.dir
            .join(format!("{CACHE_VERSION}-{}-{size}.png", hash(key)))
    }
}

fn encode(path: &Path, icon: &CachedIcon) -> Result<()> {
    let file = std::fs::File::create(path)?;
    let mut encoder = png::Encoder::new(std::io::BufWriter::new(file), icon.width, icon.height);
    encoder.set_color(png::ColorType::Rgba);
    encoder.set_depth(png::BitDepth::Eight);
    let mut writer = encoder.write_header()?;
    writer.write_image_data(&icon.rgba)?;
    Ok(())
}

fn decode(path: &Path) -> Result<CachedIcon> {
    let decoder = png::Decoder::new(std::io::BufReader::new(std::fs::File::open(path)?));
    let mut reader = decoder.read_info()?;
    let mut buffer = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buffer)?;
    buffer.truncate(info.buffer_size());

    anyhow::ensure!(
        info.color_type == png::ColorType::Rgba && info.bit_depth == png::BitDepth::Eight,
        "cached icon is not 8-bit RGBA"
    );
    Ok(CachedIcon {
        width: info.width,
        height: info.height,
        rgba: buffer,
    })
}

/// FNV-1a. Not cryptographic — it just has to be stable across runs and releases, which
/// `DefaultHasher` explicitly is not.
fn hash(key: &str) -> String {
    let mut value: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in key.as_bytes() {
        value ^= *byte as u64;
        value = value.wrapping_mul(0x0000_0100_0000_01b3);
    }
    format!("{value:016x}")
}

/// Age an entry past `MAX_AGE` for tests.
/// Age an entry past `MAX_AGE` so the expiry path can be tested.
#[cfg(test)]
fn backdate(path: &Path) {
    let old = std::time::SystemTime::now() - MAX_AGE - Duration::from_secs(60);
    let file = std::fs::OpenOptions::new().write(true).open(path).unwrap();
    file.set_modified(old).unwrap();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn icon() -> CachedIcon {
        CachedIcon {
            width: 2,
            height: 1,
            rgba: vec![1, 2, 3, 255, 4, 5, 6, 128],
        }
    }

    fn temp_cache(name: &str) -> IconCache {
        let dir = std::env::temp_dir().join(format!("lumen-icon-cache-test-{name}"));
        let _ = std::fs::remove_dir_all(&dir);
        IconCache::in_dir(dir).unwrap()
    }

    #[test]
    fn round_trips_pixels_exactly() {
        let cache = temp_cache("roundtrip");
        let original = icon();
        cache.put("App!Id", 48, &original).unwrap();
        assert_eq!(cache.get("App!Id", 48).unwrap(), original);
    }

    #[test]
    fn sizes_do_not_collide() {
        let cache = temp_cache("sizes");
        cache.put("App!Id", 48, &icon()).unwrap();
        assert!(cache.get("App!Id", 96).is_none());
    }

    #[test]
    fn a_miss_is_not_an_error() {
        let cache = temp_cache("miss");
        assert!(cache.get("never-cached", 48).is_none());
    }

    #[test]
    fn stale_entries_are_ignored() {
        let cache = temp_cache("stale");
        cache.put("App!Id", 48, &icon()).unwrap();
        backdate(&cache.path_for("App!Id", 48));
        assert!(cache.get("App!Id", 48).is_none());
    }

    #[test]
    fn invalidate_removes_every_size_for_one_app() {
        let cache = temp_cache("invalidate");
        cache.put("App!Id", 48, &icon()).unwrap();
        cache.put("App!Id", 96, &icon()).unwrap();
        cache.put("Other!Id", 48, &icon()).unwrap();
        cache.invalidate("App!Id").unwrap();
        assert!(cache.get("App!Id", 48).is_none());
        assert!(cache.get("App!Id", 96).is_none());
        assert!(cache.get("Other!Id", 48).is_some());
    }

    #[test]
    fn ids_with_awkward_characters_are_safe_as_file_names() {
        let cache = temp_cache("awkward");
        let key = r"Microsoft.WindowsTerminal_8wekyb3d8bbwe!App";
        cache.put(key, 48, &icon()).unwrap();
        assert!(cache.get(key, 48).is_some());
    }
}
