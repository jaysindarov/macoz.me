//! macOS-style window animations for any window: close (a quick shrink and fade), zoom (the
//! window's picture grows smoothly to fill the screen, or shrinks back) and minimize (it slides
//! down into the dock, narrowing as it goes, like the genie effect).
//!
//! Windows animates these itself, quickly and in its own style, so for the window being
//! animated Windows' transitions are switched off (`DWMWA_TRANSITIONS_FORCEDISABLED`, a
//! documented attribute) and a picture of the window (`PrintWindow`) is animated on a
//! Macoz overlay instead. The real window changes state at the moment the picture hides it,
//! so what the user sees never jumps. Each animation runs on the caller's thread and takes a
//! quarter of a second or so.

use std::time::{Duration, Instant};

use macoz_core::geometry::Rect;
use macoz_core::window::WindowId;
use tiny_skia::{FillRule, FilterQuality, Paint, Pattern, Pixmap, SpreadMode, Transform};

use crate::layered::LayeredWindow;
use crate::wm::{self, SysCommand};

const CLOSE_MS: u64 = 180;
const ZOOM_MS: u64 = 260;
const MINIMIZE_MS: u64 = 330;

/// Turn Windows' own open/close/minimize/maximize animation off (or back on) for a window.
fn windows_transitions(id: WindowId, off: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_TRANSITIONS_FORCEDISABLED,
    };
    let v = u32::from(off);
    // SAFETY: `v` is a live 4-byte local; a stale HWND fails harmlessly.
    unsafe {
        DwmSetWindowAttribute(
            id.0 as _,
            DWMWA_TRANSITIONS_FORCEDISABLED as u32,
            &v as *const u32 as *const _,
            4,
        );
    }
}

/// The window's picture, cropped to what the eye sees, premultiplied; and that rectangle.
fn picture(id: WindowId) -> Option<(Pixmap, Rect)> {
    let visible = wm::visible_rect(id)?;
    // The window in front: copy what is on screen, which is instant and includes Macoz's own
    // title bar over it. `PrintWindow` makes the program repaint itself, which can take
    // seconds, and shows its Windows frame rather than ours.
    if wm::foreground_snappable() == Some(id) || foreground_is(id) {
        if let Some(pic) = crate::capture::screen(
            visible,
            visible.width().max(1) as u32,
            visible.height().max(1) as u32,
        ) {
            let mut data = pic.rgba;
            for px in data.chunks_exact_mut(4) {
                px[3] = 255;
            }
            if let Some(pm) =
                Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(pic.width, pic.height)?)
            {
                return Some((pm, visible));
            }
        }
    }
    let outer = wm::outer_rect(id)?;
    let pic = crate::capture::window(id, outer.width() as u32, outer.height() as u32)?;
    let (ox, oy) = (visible.left - outer.left, visible.top - outer.top);
    let (w, h) = (
        visible.width().max(1) as u32,
        visible.height().max(1) as u32,
    );
    let mut pm = Pixmap::new(w, h)?;
    let data = pm.data_mut();
    for y in 0..h {
        let sy = y as i32 + oy;
        if sy < 0 || sy >= pic.height as i32 {
            continue;
        }
        for x in 0..w {
            let sx = x as i32 + ox;
            if sx < 0 || sx >= pic.width as i32 {
                continue;
            }
            let s = ((sy as u32 * pic.width + sx as u32) * 4) as usize;
            let d = ((y * w + x) * 4) as usize;
            data[d..d + 3].copy_from_slice(&pic.rgba[s..s + 3]);
            data[d + 3] = 255;
        }
    }
    Some((pm, visible))
}

fn foreground_is(id: WindowId) -> bool {
    // SAFETY: no arguments.
    let fg = unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
    fg as isize == id.0
}

fn ease_out(t: f32) -> f32 {
    1.0 - (1.0 - t).powi(3)
}

fn ease_in_out(t: f32) -> f32 {
    if t < 0.5 {
        4.0 * t * t * t
    } else {
        1.0 - (-2.0 * t + 2.0).powi(3) / 2.0
    }
}

/// An overlay showing frames of a picture, then going away.
struct Stage {
    window: LayeredWindow,
    pixels: Vec<u8>,
}

thread_local! {
    /// The overlay, made once and kept: destroying a Macoz surface ends its program's message
    /// loop, so it is hidden between animations instead.
    static STAGE: std::cell::RefCell<Option<Stage>> = const { std::cell::RefCell::new(None) };
}

/// The thread's overlay, lent out for one animation and handed back (hidden) afterwards.
struct Lease(Option<Stage>);

impl std::ops::Deref for Lease {
    type Target = Stage;
    fn deref(&self) -> &Stage {
        self.0.as_ref().expect("leased")
    }
}

impl std::ops::DerefMut for Lease {
    fn deref_mut(&mut self) -> &mut Stage {
        self.0.as_mut().expect("leased")
    }
}

impl Drop for Lease {
    fn drop(&mut self) {
        if let Some(stage) = self.0.take() {
            stage.window.set_visible(false);
            STAGE.with(|s| *s.borrow_mut() = Some(stage));
        }
    }
}

impl Stage {
    fn lease() -> Option<Lease> {
        if let Some(stage) = STAGE.with(|s| s.borrow_mut().take()) {
            stage.window.unhide();
            return Some(Lease(Some(stage)));
        }
        let window =
            LayeredWindow::create("MacozWindowAnimation", "Macoz window animation").ok()?;
        window.set_click_through();
        Some(Lease(Some(Self {
            window,
            pixels: Vec::new(),
        })))
    }

    /// Show `pic` drawn into the screen rectangle `at` (whose size may differ from the
    /// picture's), rounded like a window, with opacity `alpha` (0–1). `squeeze` narrows the
    /// bottom of the picture towards `squeeze_x` (screen x), for the genie look: 0 is none.
    fn frame(
        &mut self,
        pic: &Pixmap,
        at: (f32, f32, f32, f32),
        alpha: f32,
        squeeze: f32,
        squeeze_x: f32,
    ) {
        let (x, y, w, h) = at;
        let (bx, by) = (x.floor() as i32, y.floor() as i32);
        let (bw, bh) = ((x + w).ceil() as i32 - bx, (y + h).ceil() as i32 - by);
        if bw < 2 || bh < 2 {
            return;
        }
        let Some(mut pm) = Pixmap::new(bw as u32, bh as u32) else {
            return;
        };
        let (lx, ly) = (x - bx as f32, y - by as f32);
        let sx = w / pic.width() as f32;
        let sy = h / pic.height() as f32;
        if squeeze <= 0.0 {
            let shader = Pattern::new(
                pic.as_ref(),
                SpreadMode::Pad,
                FilterQuality::Bilinear,
                alpha,
                Transform::from_row(sx, 0.0, 0.0, sy, lx, ly),
            );
            let paint = Paint {
                shader,
                anti_alias: true,
                ..Paint::default()
            };
            let r = (8.0 * sx.min(sy)).max(2.0);
            if let Some(path) = rounded(lx, ly, w, h, r) {
                pm.fill_path(
                    &path,
                    &paint,
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        } else {
            // Genie: draw the picture in horizontal bands, each narrower and pulled towards
            // `squeeze_x` the lower it is.
            let bands = 24;
            let target = squeeze_x - bx as f32;
            for i in 0..bands {
                let t0 = i as f32 / bands as f32;
                let t1 = (i + 1) as f32 / bands as f32;
                let tm = (t0 + t1) / 2.0;
                let k = 1.0 - squeeze * tm * tm;
                let bw2 = w * k.max(0.02);
                let centre = lx + w / 2.0 + (target - (lx + w / 2.0)) * squeeze * tm;
                let left = centre - bw2 / 2.0;
                let top = ly + h * t0;
                let band_h = h * (t1 - t0) + 0.6;
                let shader = Pattern::new(
                    pic.as_ref(),
                    SpreadMode::Pad,
                    FilterQuality::Bilinear,
                    alpha,
                    Transform::from_row(bw2 / pic.width() as f32, 0.0, 0.0, sy, left, ly),
                );
                let paint = Paint {
                    shader,
                    anti_alias: false,
                    ..Paint::default()
                };
                if let Some(rect) = tiny_skia::Rect::from_xywh(left, top, bw2, band_h) {
                    pm.fill_rect(rect, &paint, Transform::identity(), None);
                }
            }
        }
        self.pixels.clear();
        self.pixels.extend_from_slice(pm.data());
        for px in self.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        let _ = self.window.present(bx, by, bw, bh, &self.pixels);
        self.window.raise();
    }

    /// Play `f(t)` for t from 0 to 1 over `ms`.
    fn run(&mut self, ms: u64, mut f: impl FnMut(&mut Self, f32)) {
        let start = Instant::now();
        let total = Duration::from_millis(ms);
        loop {
            let t = (start.elapsed().as_secs_f32() / total.as_secs_f32()).min(1.0);
            f(self, t);
            if t >= 1.0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(8));
        }
    }
}

fn rounded(x: f32, y: f32, w: f32, h: f32, r: f32) -> Option<tiny_skia::Path> {
    let mut pb = tiny_skia::PathBuilder::new();
    let r = r.min(w / 2.0).min(h / 2.0);
    pb.move_to(x + r, y);
    pb.line_to(x + w - r, y);
    pb.quad_to(x + w, y, x + w, y + r);
    pb.line_to(x + w, y + h - r);
    pb.quad_to(x + w, y + h, x + w - r, y + h);
    pb.line_to(x + r, y + h);
    pb.quad_to(x, y + h, x, y + h - r);
    pb.line_to(x, y + r);
    pb.quad_to(x, y, x + r, y);
    pb.close();
    pb.finish()
}

fn as_f(r: Rect) -> (f32, f32, f32, f32) {
    (
        r.left as f32,
        r.top as f32,
        r.width() as f32,
        r.height() as f32,
    )
}

fn lerp(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32), t: f32) -> (f32, f32, f32, f32) {
    (
        a.0 + (b.0 - a.0) * t,
        a.1 + (b.1 - a.1) * t,
        a.2 + (b.2 - a.2) * t,
        a.3 + (b.3 - a.3) * t,
    )
}

/// Close `id` the macOS way: ask it to close, and let its picture shrink a little and fade.
/// A program that asks "Save changes?" stays open; its picture simply fades off it.
pub fn close(id: WindowId, covered: impl FnOnce()) {
    let shot = picture(id);
    windows_transitions(id, true);
    let Some(((pic, rect), mut stage)) = shot.zip(Stage::lease()) else {
        covered();
        wm::sys_command(id, SysCommand::Close);
        return;
    };
    let from = as_f(rect);
    stage.frame(&pic, from, 1.0, 0.0, 0.0);
    covered();
    wm::sys_command(id, SysCommand::Close);
    stage.run(CLOSE_MS, |st, t| {
        let e = ease_out(t);
        let k = 1.0 - 0.06 * e;
        let (w, h) = (from.2 * k, from.3 * k);
        let at = (
            from.0 + (from.2 - w) / 2.0,
            from.1 + (from.3 - h) / 2.0,
            w,
            h,
        );
        st.frame(&pic, at, 1.0 - e, 0.0, 0.0);
    });
    windows_transitions(id, false);
}

/// Zoom `id` (maximize, or restore if it is maximized) with its picture growing or shrinking
/// smoothly between the two sizes.
pub fn zoom(id: WindowId, covered: impl FnOnce()) {
    let maximized = wm::is_maximized(id);
    let shot = picture(id);
    windows_transitions(id, true);
    let stage = Stage::lease();
    let Some(((pic, from_rect), mut stage)) = shot.zip(stage) else {
        covered();
        wm::sys_command(id, SysCommand::Zoom);
        return;
    };
    let from = as_f(from_rect);
    stage.frame(&pic, from, 1.0, 0.0, 0.0);
    covered();
    // Change the real window under the picture, then find where it went.
    wm::sys_command_now(id, SysCommand::Zoom);
    let to = wm::visible_rect(id).map(as_f).unwrap_or(from);
    let _ = maximized;
    stage.run(ZOOM_MS, |st, t| {
        st.frame(&pic, lerp(from, to, ease_in_out(t)), 1.0, 0.0, 0.0);
    });
    // Let the real window paint at its new size before the picture goes.
    std::thread::sleep(Duration::from_millis(40));
    windows_transitions(id, false);
}

/// Minimize `id` into the dock (the bottom centre of its screen, or `towards`), its picture
/// narrowing and sliding down like the genie effect.
pub fn minimize(id: WindowId, towards: Option<(i32, i32)>, covered: impl FnOnce()) {
    let shot = picture(id);
    windows_transitions(id, true);
    let Some(((pic, rect), mut stage)) = shot.zip(Stage::lease()) else {
        covered();
        wm::sys_command(id, SysCommand::Minimize);
        return;
    };
    let from = as_f(rect);
    let (tx, ty) = towards.unwrap_or_else(|| {
        let m = crate::monitor::all()
            .into_iter()
            .find(|m| {
                let c = (rect.left + rect.width() / 2, rect.top + rect.height() / 2);
                c.0 >= m.rect.left && c.0 < m.rect.right && c.1 >= m.rect.top && c.1 < m.rect.bottom
            })
            .map(|m| m.rect)
            .unwrap_or(rect);
        (m.left + m.width() / 2, m.bottom - 40)
    });
    stage.frame(&pic, from, 1.0, 0.0, 0.0);
    covered();
    wm::sys_command_now(id, SysCommand::Minimize);
    stage.run(MINIMIZE_MS, |st, t| {
        let e = ease_in_out(t);
        // The top edge falls to the dock; the bottom gets there first.
        let top = from.1 + (ty as f32 - from.1) * e;
        let h = (from.3 * (1.0 - e)).max(2.0);
        let squeeze = (e * 1.6).min(0.98);
        st.frame(
            &pic,
            (from.0, top, from.2, h),
            1.0 - e * 0.5,
            squeeze,
            tx as f32,
        );
    });
    windows_transitions(id, false);
}
