//! Icon service — cache first, shell second.
//!
//! The dock asks for an icon by AppUserModelID and a pixel size; it should never know
//! whether that came off disk or out of COM. Extraction is the slow path and happens
//! once per app per size (`plan.md` Phase 1).

use anyhow::Result;
use lumen_core::{CachedIcon, IconCache};
use lumen_winapi::icons;
use tracing::{debug, trace};

pub struct IconService {
    cache: IconCache,
    /// Counters, so `--dump` and the logs can show whether the cache is doing its job.
    hits: u32,
    misses: u32,
}

impl IconService {
    pub fn open() -> Result<Self> {
        Ok(Self {
            cache: IconCache::open()?,
            hits: 0,
            misses: 0,
        })
    }

    /// Icon for an app at `size` physical pixels. Caller must be in a COM apartment.
    ///
    /// `store` is false for read-only diagnostics that should leave no trace.
    pub fn get(&mut self, aumid: &str, size: u32, store: bool) -> Result<CachedIcon> {
        if let Some(icon) = self.cache.get(aumid, size) {
            self.hits += 1;
            trace!(aumid, size, "icon cache hit");
            return Ok(icon);
        }

        self.misses += 1;
        let extracted = icons::for_app(aumid, size)?;
        let icon = CachedIcon {
            width: extracted.width,
            height: extracted.height,
            rgba: extracted.rgba,
        };

        if store {
            if let Err(err) = self.cache.put(aumid, size, &icon) {
                // A cache we cannot write to is a performance problem, not a failure.
                debug!(aumid, error = %err, "could not cache icon");
            }
        }
        Ok(icon)
    }

    pub fn stats(&self) -> (u32, u32) {
        (self.hits, self.misses)
    }

    pub fn entry_count(&self) -> usize {
        self.cache.entry_count()
    }
}
