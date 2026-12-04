//! Pictures of windows and of the screen, for the switcher and Mission Control.
//!
//! `PrintWindow` with `PW_RENDERFULLCONTENT` asks the window to paint itself, which works for
//! most programs (including DirectComposition ones) without DWM thumbnails. It cannot see a
//! window on another virtual desktop (DWM cloaks it), so callers keep the last good picture.

use macoz_core::geometry::Rect;
use macoz_core::window::WindowId;
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Gdi::{
    BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC,
    SelectObject, SetStretchBltMode, StretchBlt, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
    DIB_RGB_COLORS, HALFTONE, HGDIOBJ, SRCCOPY,
};
use windows_sys::Win32::Storage::Xps::{PrintWindow, PRINT_WINDOW_FLAGS};
use windows_sys::Win32::UI::WindowsAndMessaging::GetWindowRect;

/// `PW_RENDERFULLCONTENT`.
const FULL_CONTENT: PRINT_WINDOW_FLAGS = 2;

/// A picture: straight RGBA, top-down.
#[derive(Clone)]
pub struct Picture {
    pub rgba: Vec<u8>,
    pub width: u32,
    pub height: u32,
}

/// A top-down 32-bit DIB section and the device context holding it.
struct Dib {
    dc: windows_sys::Win32::Graphics::Gdi::HDC,
    bitmap: windows_sys::Win32::Graphics::Gdi::HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Dib {
    fn new(w: i32, h: i32) -> Option<Self> {
        if w <= 0 || h <= 0 {
            return None;
        }
        // SAFETY: standard DIB section creation; every handle is released in `Drop`.
        unsafe {
            let screen = GetDC(std::ptr::null_mut());
            let dc = CreateCompatibleDC(screen);
            ReleaseDC(std::ptr::null_mut(), screen);
            if dc.is_null() {
                return None;
            }
            let mut info: BITMAPINFO = std::mem::zeroed();
            info.bmiHeader = BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB,
                ..std::mem::zeroed()
            };
            let mut bits: *mut core::ffi::c_void = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                dc,
                &info,
                DIB_RGB_COLORS,
                &mut bits,
                std::ptr::null_mut(),
                0,
            );
            if bitmap.is_null() || bits.is_null() {
                DeleteDC(dc);
                return None;
            }
            let old = SelectObject(dc, bitmap as HGDIOBJ);
            Some(Self {
                dc,
                bitmap,
                old,
                bits: bits as *mut u8,
                w,
                h,
            })
        }
    }

    /// The pixels as RGBA with alpha forced opaque (window captures carry no alpha).
    fn to_picture(&self) -> Picture {
        let len = self.w as usize * self.h as usize * 4;
        // SAFETY: `bits` points at `w*h*4` bytes owned by the DIB section, alive until drop.
        let src = unsafe { std::slice::from_raw_parts(self.bits, len) };
        let mut rgba = src.to_vec();
        for px in rgba.chunks_exact_mut(4) {
            px.swap(0, 2);
            px[3] = 255;
        }
        Picture {
            rgba,
            width: self.w as u32,
            height: self.h as u32,
        }
    }
}

impl Drop for Dib {
    fn drop(&mut self) {
        // SAFETY: our own GDI objects, released once.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.dc);
        }
    }
}

/// Shrink to at most `max_w` x `max_h`, keeping the shape. Box filter; plenty for thumbnails.
pub fn shrink(p: &Picture, max_w: u32, max_h: u32) -> Picture {
    let scale = (max_w as f32 / p.width as f32)
        .min(max_h as f32 / p.height as f32)
        .min(1.0);
    if scale >= 1.0 {
        return p.clone();
    }
    let (nw, nh) = (
        ((p.width as f32 * scale) as u32).max(1),
        ((p.height as f32 * scale) as u32).max(1),
    );
    let mut out = vec![0u8; nw as usize * nh as usize * 4];
    for y in 0..nh {
        let sy0 = (y as u64 * p.height as u64 / nh as u64) as u32;
        let sy1 = (((y + 1) as u64 * p.height as u64 / nh as u64) as u32)
            .max(sy0 + 1)
            .min(p.height);
        for x in 0..nw {
            let sx0 = (x as u64 * p.width as u64 / nw as u64) as u32;
            let sx1 = (((x + 1) as u64 * p.width as u64 / nw as u64) as u32)
                .max(sx0 + 1)
                .min(p.width);
            let mut sum = [0u32; 4];
            let mut n = 0u32;
            for sy in sy0..sy1 {
                for sx in sx0..sx1 {
                    let i = (sy as usize * p.width as usize + sx as usize) * 4;
                    for c in 0..4 {
                        sum[c] += p.rgba[i + c] as u32;
                    }
                    n += 1;
                }
            }
            let o = (y as usize * nw as usize + x as usize) * 4;
            for c in 0..4 {
                out[o + c] = (sum[c] / n.max(1)) as u8;
            }
        }
    }
    Picture {
        rgba: out,
        width: nw,
        height: nh,
    }
}

/// A picture of one window, shrunk to fit `max_w` x `max_h`. `None` for a window that will not
/// paint (minimized, cloaked, gone) or paints nothing at all.
pub fn window(id: WindowId, max_w: u32, max_h: u32) -> Option<Picture> {
    let hwnd = id.0 as HWND;
    // A window that is not answering would block `PrintWindow` for as long as it hangs.
    // SAFETY: a stale HWND returns false.
    if unsafe { windows_sys::Win32::UI::WindowsAndMessaging::IsHungAppWindow(hwnd) } != 0 {
        return None;
    }
    // SAFETY: a stale HWND fails; `r` is a local out-parameter.
    let (w, h) = unsafe {
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return None;
        }
        (r.right - r.left, r.bottom - r.top)
    };
    let dib = Dib::new(w, h)?;
    // SAFETY: `dib.dc` is a live memory DC with a bitmap selected.
    let ok = unsafe { PrintWindow(hwnd, dib.dc, FULL_CONTENT) } != 0;
    if !ok {
        return None;
    }
    let pic = dib.to_picture();
    // A window that painted nothing comes back all black with full alpha we forced on.
    let blank = pic
        .rgba
        .chunks_exact(4)
        .step_by(97)
        .all(|p| p[0] == 0 && p[1] == 0 && p[2] == 0);
    if blank {
        return None;
    }
    Some(shrink(&pic, max_w, max_h))
}

/// A picture of part of the screen (everything visible, Macoz's own surfaces included),
/// scaled to fit `max_w` x `max_h`.
pub fn screen(area: Rect, max_w: u32, max_h: u32) -> Option<Picture> {
    let (w, h) = (area.width(), area.height());
    let scale = (max_w as f32 / w as f32)
        .min(max_h as f32 / h as f32)
        .min(1.0);
    let (tw, th) = (
        ((w as f32 * scale) as i32).max(1),
        ((h as f32 * scale) as i32).max(1),
    );
    let dib = Dib::new(tw, th)?;
    // SAFETY: the screen DC is released; the destination is our live DIB.
    unsafe {
        let screen = GetDC(std::ptr::null_mut());
        if screen.is_null() {
            return None;
        }
        SetStretchBltMode(dib.dc, HALFTONE);
        let ok = if (scale - 1.0).abs() < f32::EPSILON {
            BitBlt(dib.dc, 0, 0, tw, th, screen, area.left, area.top, SRCCOPY)
        } else {
            StretchBlt(
                dib.dc, 0, 0, tw, th, screen, area.left, area.top, w, h, SRCCOPY,
            )
        };
        ReleaseDC(std::ptr::null_mut(), screen);
        if ok == 0 {
            return None;
        }
    }
    Some(dib.to_picture())
}

/// Pictures of several windows, giving up after `budget_ms`. Captures run on a helper thread
/// because `PrintWindow` waits for the target to paint and a target that stalls would otherwise
/// freeze whoever asked (and, with a keyboard hook installed, the whole keyboard). Whatever
/// finished in time is returned; a straggler is abandoned and its result dropped.
pub fn windows_within(
    ids: &[WindowId],
    max_w: u32,
    max_h: u32,
    budget_ms: u64,
) -> Vec<(WindowId, Picture)> {
    use std::sync::mpsc::{channel, RecvTimeoutError};
    use std::time::{Duration, Instant};
    let (tx, rx) = channel();
    let list = ids.to_vec();
    std::thread::spawn(move || {
        for id in list {
            if let Some(p) = window(id, max_w, max_h) {
                if tx.send((id, p)).is_err() {
                    return; // the caller gave up
                }
            }
        }
    });
    let deadline = Instant::now() + Duration::from_millis(budget_ms);
    let mut out = Vec::new();
    loop {
        let left = deadline.saturating_duration_since(Instant::now());
        match rx.recv_timeout(left) {
            Ok(item) => out.push(item),
            Err(RecvTimeoutError::Timeout) | Err(RecvTimeoutError::Disconnected) => break,
        }
    }
    out
}

/// Draw an icon handle (another program's notification icon, for instance) at `size` pixels.
/// Icons with an alpha channel keep it; old ones without come back opaque.
pub fn icon(hicon: u32, size: u32) -> Option<Picture> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{DrawIconEx, DI_NORMAL};
    if hicon == 0 {
        return None;
    }
    let dib = Dib::new(size as i32, size as i32)?;
    // SAFETY: drawing a (possibly stale) icon handle into our own DIB; failure is reported.
    let ok = unsafe {
        DrawIconEx(
            dib.dc,
            0,
            0,
            hicon as usize as _,
            size as i32,
            size as i32,
            0,
            std::ptr::null_mut(),
            DI_NORMAL,
        )
    } != 0;
    if !ok {
        return None;
    }
    let len = (size * size * 4) as usize;
    // SAFETY: the DIB holds exactly `size*size*4` bytes until it is dropped below.
    let src = unsafe { std::slice::from_raw_parts(dib.bits, len) }.to_vec();
    let rgba = macoz_core::pixels::bgra_to_rgba(src);
    Some(Picture {
        rgba,
        width: size,
        height: size,
    })
}
