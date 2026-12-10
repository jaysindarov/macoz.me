//! App icon extraction — `plan.md` Phase 1, `knowledge.md` §15.2.
//!
//! Icons come from `IShellItemImageFactory`, **not** `SHGetFileInfo`. `SHGetFileInfo`
//! tops out at 32×32 and knows nothing about packaged apps; the image factory returns the
//! real asset at whatever size we ask for, including the 256px and larger images modern
//! apps ship, and it works for Win32 and MSIX alike.
//!
//! The result is straight (non-premultiplied) RGBA, because that is what both our `wgpu`
//! renderer and a PNG encoder want. Windows hands back premultiplied BGRA, so there is a
//! conversion here — getting it wrong makes every icon look like it has a dark halo.

use anyhow::{bail, Context, Result};
use macoz_core::pixels::bgra_to_rgba;
use windows::core::{Interface, HSTRING};
use windows::Win32::Foundation::SIZE;
use windows::Win32::Graphics::Gdi::{
    DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HGDIOBJ,
};
use windows::Win32::UI::Shell::{
    IShellItem, IShellItemImageFactory, SHCreateItemFromParsingName, SIIGBF_BIGGERSIZEOK,
    SIIGBF_RESIZETOFIT,
};

/// An icon as straight RGBA8, top-down, `width * height * 4` bytes.
#[derive(Clone, PartialEq, Eq)]
pub struct IconBitmap {
    pub width: u32,
    pub height: u32,
    pub rgba: Vec<u8>,
}

impl std::fmt::Debug for IconBitmap {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("IconBitmap")
            .field("width", &self.width)
            .field("height", &self.height)
            .field("bytes", &self.rgba.len())
            .finish()
    }
}

/// Fetch an app's icon at `size` logical-to-physical pixels square.
///
/// The caller must already be in a COM apartment (`apps::ComApartment::enter`). Ask for
/// the size you will actually draw at: the shell picks the best source asset for it, so
/// asking for 48 and scaling up looks worse than asking for 96.
pub fn for_app(aumid: &str, size: u32) -> Result<IconBitmap> {
    let path = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
    // SAFETY: `path` outlives the call; the returned interface is reference counted.
    let item: IShellItem = unsafe {
        SHCreateItemFromParsingName(&path, None).with_context(|| format!("resolving {aumid}"))?
    };
    from_shell_item(&item, size)
}

/// Fetch the icon for any shell item — a file, a folder, a pinned document.
pub fn for_path(path: &str, size: u32) -> Result<IconBitmap> {
    let path = HSTRING::from(path);
    // SAFETY: as above.
    let item: IShellItem =
        unsafe { SHCreateItemFromParsingName(&path, None).context("resolving the shell path")? };
    from_shell_item(&item, size)
}

fn from_shell_item(item: &IShellItem, size: u32) -> Result<IconBitmap> {
    let factory: IShellItemImageFactory = item
        .cast()
        .context("this shell item has no image factory")?;

    // SAFETY: the bitmap is deleted on every path below, including the error paths.
    let hbitmap = unsafe {
        factory
            .GetImage(
                SIZE {
                    cx: size as i32,
                    cy: size as i32,
                },
                // RESIZETOFIT keeps the aspect ratio; BIGGERSIZEOK lets the shell hand
                // back a larger source asset rather than upscaling a small one.
                SIIGBF_RESIZETOFIT | SIIGBF_BIGGERSIZEOK,
            )
            .context("the shell has no image for this item")?
    };

    let result = convert(hbitmap);
    // SAFETY: we own the bitmap; deleting it twice is prevented by doing it exactly here.
    unsafe {
        let _ = DeleteObject(HGDIOBJ(hbitmap.0));
    }
    result
}

fn convert(hbitmap: windows::Win32::Graphics::Gdi::HBITMAP) -> Result<IconBitmap> {
    // SAFETY: every pointer below points at a local that outlives its call, and the
    // device context is released on every path.
    unsafe {
        let mut bitmap = BITMAP::default();
        let written = GetObjectW(
            HGDIOBJ(hbitmap.0),
            std::mem::size_of::<BITMAP>() as i32,
            Some(&mut bitmap as *mut BITMAP as *mut core::ffi::c_void),
        );
        if written == 0 || bitmap.bmWidth <= 0 || bitmap.bmHeight <= 0 {
            bail!("GetObjectW could not describe the icon bitmap");
        }

        let width = bitmap.bmWidth as u32;
        let height = bitmap.bmHeight as u32;

        let mut info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: bitmap.bmWidth,
                // Negative height asks for a top-down image, which saves flipping it.
                biHeight: -bitmap.bmHeight,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };

        let mut buffer = vec![0u8; (width * height * 4) as usize];
        let hdc = GetDC(None);
        let rows = GetDIBits(
            hdc,
            hbitmap,
            0,
            height,
            Some(buffer.as_mut_ptr() as *mut core::ffi::c_void),
            &mut info,
            DIB_RGB_COLORS,
        );
        ReleaseDC(None, hdc);

        if rows == 0 {
            bail!("GetDIBits returned no rows");
        }

        Ok(IconBitmap {
            width,
            height,
            rgba: bgra_to_rgba(buffer),
        })
    }
}

// ---- Macoz's icon look ---------------------------------------------------------------------------

/// Whether Macoz's own icon look is on (`general.macoz_icons`, read once per process: the
/// setting takes effect at the next start).
pub fn macoz_icons() -> bool {
    static ON: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *ON.get_or_init(|| {
        macoz_core::Config::read_existing()
            .map(|c| c.general.macoz_icons)
            .unwrap_or(true)
    })
}

fn from_art(art: macoz_core::icon_art::Rgba) -> IconBitmap {
    IconBitmap {
        width: art.width,
        height: art.height,
        rgba: art.data,
    }
}

fn tiled(raw: IconBitmap, size: u32) -> IconBitmap {
    macoz_core::icon_art::on_tile(&raw.rgba, raw.width, raw.height, size)
        .map(from_art)
        .unwrap_or(raw)
}

/// An installed app's icon in Macoz's look: original artwork for system apps, anything else
/// on a tile. With the look off, Windows' own icon.
pub fn styled_app(aumid: &str, size: u32) -> Result<IconBitmap> {
    use macoz_core::icon_art;
    if !macoz_icons() {
        return for_app(aumid, size);
    }
    let art = icon_art::art_for_app(aumid).or_else(|| {
        // Shortcuts with generated IDs (`Microsoft.AutoGenerated.{GUID}`) say what they are
        // only in their name.
        app_display_name(aumid).and_then(|n| icon_art::art_for_name(&n))
    });
    if let Some(icon) = art.and_then(|a| icon_art::render(a, size)) {
        return Ok(from_art(icon));
    }
    Ok(tiled(for_app(aumid, size)?, size))
}

/// A file's or folder's icon in Macoz's look: original artwork for folders, the Trash and
/// system programs, other programs on a tile, documents as Windows draws them (so file types
/// stay recognisable). With the look off, Windows' own icon.
pub fn styled_path(path: &str, size: u32) -> Result<IconBitmap> {
    use macoz_core::icon_art::{self, Art};
    if !macoz_icons() {
        return for_path(path, size);
    }
    let is_dir = !path.starts_with("::") && std::path::Path::new(path).is_dir();
    if let Some(art) = icon_art::art_for_path(path, is_dir) {
        let art = match art {
            Art::Trash { .. } => Art::Trash {
                full: crate::recycle_bin::query().is_ok_and(|s| !s.is_empty()),
            },
            other => other,
        };
        if let Some(icon) = icon_art::render(art, size) {
            return Ok(from_art(icon));
        }
    }
    let raw = for_path(path, size)?;
    Ok(if icon_art::is_program(path) {
        tiled(raw, size)
    } else {
        raw
    })
}

/// An installed app's display name ("Command Prompt").
fn app_display_name(aumid: &str) -> Option<String> {
    let path = HSTRING::from(format!("shell:AppsFolder\\{aumid}"));
    // SAFETY: `path` outlives the call; the returned interface is reference counted.
    let item: IShellItem = unsafe { SHCreateItemFromParsingName(&path, None).ok()? };
    crate::apps::display_name_raw(&item, windows::Win32::UI::Shell::SIGDN_NORMALDISPLAY)
}

/// The Trash in Macoz's look, full or empty; Windows' Recycle Bin icon with the look off.
pub fn styled_trash(full: bool, size: u32) -> Result<IconBitmap> {
    use macoz_core::icon_art::{self, Art};
    if macoz_icons() {
        if let Some(icon) = icon_art::render(Art::Trash { full }, size) {
            return Ok(from_art(icon));
        }
    }
    for_path(crate::recycle_bin::PARSING_NAME, size)
}

/// Cache keys get this prefix while Macoz's look is on, so switching it never shows the
/// other look's cached icons. Bump the number when the artwork or its rules change, so cached
/// icons are drawn again.
fn look_prefix() -> &'static str {
    if macoz_icons() {
        "m3:"
    } else {
        ""
    }
}

/// Cache first, shell second: icons by app ID or by file path, at a pixel size.
///
/// Shared by the shell's `--dump` and the dock. Extraction is the slow path (a COM round
/// trip and a GDI blit) and happens once per item per size; after that the PNG cache in
/// `%APPDATA%\Macoz\cache\icons` answers.
pub struct IconService {
    cache: macoz_core::IconCache,
    hits: u32,
    misses: u32,
}

impl IconService {
    pub fn open() -> Result<Self> {
        Ok(Self {
            cache: macoz_core::IconCache::open()?,
            hits: 0,
            misses: 0,
        })
    }

    /// Icon for an installed app. `store` is false for diagnostics that should leave no trace.
    pub fn app(&mut self, aumid: &str, size: u32, store: bool) -> Result<macoz_core::CachedIcon> {
        self.get(
            &format!("{}app:{aumid}", look_prefix()),
            size,
            store,
            || styled_app(aumid, size),
        )
    }

    /// Icon for a file, usually an `.exe` whose windows match no installed app.
    pub fn file(&mut self, path: &str, size: u32, store: bool) -> Result<macoz_core::CachedIcon> {
        self.get(
            &format!("{}file:{}", look_prefix(), path.to_ascii_lowercase()),
            size,
            store,
            || styled_path(path, size),
        )
    }

    /// The Recycle Bin's icon, full or empty. Cached per state: the shell draws whichever is
    /// current, so the first extraction in each state fills that state's slot.
    pub fn recycle_bin(&mut self, full: bool, size: u32) -> Result<macoz_core::CachedIcon> {
        let key = format!(
            "{}recycle-bin:{}",
            look_prefix(),
            if full { "full" } else { "empty" }
        );
        self.get(&key, size, true, || styled_trash(full, size))
    }

    fn get(
        &mut self,
        key: &str,
        size: u32,
        store: bool,
        extract: impl FnOnce() -> Result<IconBitmap>,
    ) -> Result<macoz_core::CachedIcon> {
        if let Some(icon) = self.cache.get(key, size) {
            self.hits += 1;
            return Ok(icon);
        }
        self.misses += 1;
        let bitmap = extract()?;
        let icon = macoz_core::CachedIcon {
            width: bitmap.width,
            height: bitmap.height,
            rgba: bitmap.rgba,
        };
        if store {
            if let Err(err) = self.cache.put(key, size, &icon) {
                // A cache we cannot write to costs speed, not correctness.
                tracing::debug!(key, error = %err, "could not cache icon");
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
