//! The Finder-style window: a normal top-level window whose frame Macoz draws (toolbar and
//! sidebar, painted from a pixel buffer) around Windows' own file view, hosted with the
//! documented `IExplorerBrowser` control. Windows lists, opens, copies, renames, drags and
//! drops the files; Macoz only draws the frame.
//!
//! - The window has no Windows title bar (`WM_NCCALCSIZE`), keeps its resize borders, and
//!   reports the toolbar as caption (`WM_NCHITTEST`), so dragging, snapping and
//!   double-click-to-zoom are Windows' own. Areas the app marks as controls stay clickable.
//! - DWM draws live acrylic behind the whole window (`DWMWA_SYSTEMBACKDROP_TYPE`); the app's
//!   pixels are premultiplied, so a translucent sidebar shows the blurred desktop through it.
//! - Events reach the app as [`SurfaceEvent`]s through the same queue as Macoz's other
//!   surfaces (`layered::drain_events`).

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

use anyhow::{bail, Context, Result};
use windows::core::HSTRING;
use windows::Win32::Foundation::{HWND as WHWND, RECT as WRECT};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER};
use windows::Win32::UI::Shell::{
    ExplorerBrowser, IExplorerBrowser, IFolderView, IFolderView2, IPersistFolder2, IShellItem,
    IShellView, SHCreateItemFromParsingName, SHGetNameFromIDList, EBO_NOBORDER, FOLDERSETTINGS,
    FVM_DETAILS, FVM_ICON, FVM_LIST, FWF_NOHEADERINALLVIEWS, FWF_NOWEBVIEW,
    SIGDN_DESKTOPABSOLUTEPARSING, SIGDN_NORMALDISPLAY,
};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, EndPaint,
    GetDC, InvalidateRect, ReleaseDC, ScreenToClient, SelectObject, BITMAPINFO, BITMAPINFOHEADER,
    BI_RGB, DIB_RGB_COLORS, HBITMAP, HDC, HGDIOBJ, PAINTSTRUCT, SRCCOPY,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::layered::{push, Button, SurfaceEvent};
use crate::wide::to_wide;

/// How the files are shown.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Icons,
    List,
    Columns,
}

thread_local! {
    /// Width of the glass sidebar, physical pixels.
    static GLASS_LEFT: Cell<i32> = const { Cell::new(200) };
    /// Toolbar height in physical pixels: the strip that drags the window.
    static CAPTION_H: Cell<i32> = const { Cell::new(52) };
    /// Rectangles (client pixels) inside the toolbar that are controls, not caption.
    static CONTROLS: RefCell<Vec<RECT>> = const { RefCell::new(Vec::new()) };
    static BACK: RefCell<Option<Back>> = const { RefCell::new(None) };
}

struct Back {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    w: i32,
    h: i32,
}

impl Drop for Back {
    fn drop(&mut self) {
        // SAFETY: handles created together in `back_for`, released once here.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.dc);
        }
    }
}

fn back_for(w: i32, h: i32) -> Option<Back> {
    // SAFETY: standard DIB section creation; released by `Back::drop`.
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(null_mut(), screen);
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
        let mut bits = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(dc);
            return None;
        }
        let old = SelectObject(dc, bitmap as HGDIOBJ);
        Some(Back {
            dc,
            bitmap,
            old,
            bits: bits as *mut u8,
            w,
            h,
        })
    }
}

/// The Finder window and the file view inside it.
pub struct FinderWindow {
    hwnd: HWND,
    browser: IExplorerBrowser,
}

fn lo(l: LPARAM) -> i32 {
    (l & 0xFFFF) as u16 as i16 as i32
}
fn hi(l: LPARAM) -> i32 {
    ((l >> 16) & 0xFFFF) as u16 as i16 as i32
}

impl FinderWindow {
    /// Make the window (hidden) at `x`, `y`, `w` × `h` physical pixels, showing `path`.
    /// The caller must be in a single-threaded COM apartment.
    pub fn create(title: &str, x: i32, y: i32, w: i32, h: i32, path: &str) -> Result<Self> {
        // Before any control exists: controls pick their theme when they are made.
        allow_dark(!crate::wm::system_prefers_light());
        let class = to_wide("FinderWindowClass");
        let title_w = to_wide(title);
        // SAFETY: standard class registration and window creation; buffers outlive the calls.
        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(null());
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinstance;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            RegisterClassW(&wc);
            CreateWindowExW(
                0,
                class.as_ptr(),
                title_w.as_ptr(),
                WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
                x,
                y,
                w,
                h,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if hwnd.is_null() {
            bail!("could not create the Finder window");
        }
        // Recalculate the frame now that `WM_NCCALCSIZE` removes the Windows title bar.
        // SAFETY: our own live window.
        unsafe {
            SetWindowPos(
                hwnd,
                null_mut(),
                0,
                0,
                0,
                0,
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
        glass(hwnd, crate::wm::system_prefers_light());
        // SAFETY: COM object creation and initialisation against our own live window.
        let browser: IExplorerBrowser = unsafe {
            let b: IExplorerBrowser =
                CoCreateInstance(&ExplorerBrowser, None, CLSCTX_INPROC_SERVER)
                    .context("Windows' file view is not available")?;
            let fs = FOLDERSETTINGS {
                ViewMode: FVM_ICON.0 as u32,
                fFlags: (FWF_NOWEBVIEW.0 | FWF_NOHEADERINALLVIEWS.0) as u32,
            };
            let r = WRECT {
                left: 0,
                top: 0,
                right: 10,
                bottom: 10,
            };
            b.Initialize(WHWND(hwnd as _), &r, Some(&fs))
                .context("starting Windows' file view")?;
            // The file view alone: no command bar, navigation pane or details pane.
            b.SetOptions(EBO_NOBORDER)?;
            b
        };
        let me = Self { hwnd, browser };
        me.browse(path)?;
        Ok(me)
    }

    /// Show the folder at `path` (a file system path or a shell path such as
    /// `shell:RecycleBinFolder`).
    pub fn browse(&self, path: &str) -> Result<()> {
        let p = HSTRING::from(path);
        // SAFETY: `p` outlives the call; COM manages the item's lifetime.
        unsafe {
            let item: IShellItem =
                SHCreateItemFromParsingName(&p, None).with_context(|| format!("opening {path}"))?;
            self.browser.BrowseToObject(&item, 0)?;
        }
        self.dark_items(!crate::wm::system_prefers_light());
        Ok(())
    }

    /// Back (`-1`), forward (`1`) or up to the parent folder (`0`).
    pub fn go(&self, step: i32) {
        const SBSP_PARENT: u32 = 0x2000;
        const SBSP_NAVIGATEBACK: u32 = 0x4000;
        const SBSP_NAVIGATEFORWARD: u32 = 0x8000;
        let flag = match step {
            -1 => SBSP_NAVIGATEBACK,
            1 => SBSP_NAVIGATEFORWARD,
            _ => SBSP_PARENT,
        };
        // SAFETY: a null ID list with a relative flag is the documented way to step.
        unsafe {
            let _ = self.browser.BrowseToIDList(null(), flag);
        }
        self.dark_items(!crate::wm::system_prefers_light());
    }

    /// The folder on show: its display name and its full parsing path.
    pub fn current(&self) -> Option<(String, String)> {
        // SAFETY: the ID list is freed with `CoTaskMemFree` as the contract requires.
        unsafe {
            let view: IFolderView = self.browser.GetCurrentView().ok()?;
            let folder: IPersistFolder2 = view.GetFolder().ok()?;
            let pidl = folder.GetCurFolder().ok()?;
            let name = SHGetNameFromIDList(pidl, SIGDN_NORMALDISPLAY).ok();
            let path = SHGetNameFromIDList(pidl, SIGDN_DESKTOPABSOLUTEPARSING).ok();
            let take = |p: Option<windows::core::PWSTR>| {
                p.and_then(|p| {
                    let s = p.to_string().ok();
                    CoTaskMemFree(Some(p.0 as *const _));
                    s
                })
            };
            let out = (take(name)?, take(path).unwrap_or_default());
            CoTaskMemFree(Some(pidl as *const _));
            Some(out)
        }
    }

    pub fn set_view(&self, view: View) {
        // SAFETY: plain COM calls on the live view.
        unsafe {
            if let Ok(v) = self.browser.GetCurrentView::<IFolderView2>() {
                let (mode, size) = match view {
                    View::Icons => (FVM_ICON, 64),
                    View::List => (FVM_LIST, 16),
                    View::Columns => (FVM_DETAILS, 16),
                };
                let _ = v.SetViewModeAndIconSize(mode, size);
            }
        }
    }

    /// Ask the file view to draw dark, matching a dark frame (`DarkMode_ItemsView`, the theme
    /// File Explorer itself uses for its view).
    pub fn dark_items(&self, dark: bool) {
        use windows_sys::Win32::UI::Controls::SetWindowTheme;
        allow_dark(dark);
        // SAFETY: the view's window and its children are live; strings outlive the calls.
        unsafe {
            // The documented way to colour a file view: its background and text.
            if let Ok(vp) = self
                .browser
                .GetCurrentView::<windows::Win32::UI::Shell::IVisualProperties>()
            {
                use windows::Win32::Foundation::COLORREF;
                use windows::Win32::UI::Shell::{VPCF_BACKGROUND, VPCF_TEXT};
                let rgb = |r: u32, g: u32, b: u32| COLORREF(r | (g << 8) | (b << 16));
                let (bg, fg) = if dark {
                    (rgb(32, 32, 34), rgb(236, 236, 240))
                } else {
                    (rgb(251, 251, 252), rgb(30, 30, 32))
                };
                let a = vp.SetColor(VPCF_BACKGROUND, bg);
                let b = vp.SetColor(VPCF_TEXT, fg);
                tracing::debug!(?a, ?b, dark, "file view colours");
            } else {
                tracing::debug!("file view has no visual properties yet");
            }
            let Ok(view) = self.browser.GetCurrentView::<IShellView>() else {
                return;
            };
            let Ok(h) = view.GetWindow() else { return };
            let theme = to_wide(if dark {
                "DarkMode_ItemsView"
            } else {
                "ItemsView"
            });
            let mut stack = vec![h.0 as HWND];
            while let Some(w) = stack.pop() {
                allow_dark_window(w, dark);
                SetWindowTheme(w, theme.as_ptr(), null());
                SendMessageW(w, WM_THEMECHANGED, 0, 0);
                let mut c = GetWindow(w, GW_CHILD);
                while !c.is_null() {
                    stack.push(c);
                    c = GetWindow(c, GW_HWNDNEXT);
                }
            }
        }
    }

    /// Where the file view sits, client pixels.
    pub fn place_view(&self, left: i32, top: i32, right: i32, bottom: i32) {
        // SAFETY: plain COM call.
        unsafe {
            let _ = self.browser.SetRect(
                None,
                WRECT {
                    left,
                    top,
                    right,
                    bottom,
                },
            );
        }
    }

    /// How wide the frosted sidebar is, physical pixels.
    pub fn set_sidebar(&self, width: i32) {
        if GLASS_LEFT.with(|g| g.replace(width)) != width {
            glass(self.hwnd, crate::wm::system_prefers_light());
        }
    }

    /// The toolbar height (it drags the window) and the control rectangles inside it.
    pub fn set_caption(&self, height: i32, controls: &[(i32, i32, i32, i32)]) {
        CAPTION_H.with(|c| c.set(height));
        CONTROLS.with(|c| {
            *c.borrow_mut() = controls
                .iter()
                .map(|&(left, top, right, bottom)| RECT {
                    left,
                    top,
                    right,
                    bottom,
                })
                .collect();
        });
    }

    /// Paint the frame: premultiplied BGRA, `w` × `h`, the client size.
    pub fn present(&self, w: i32, h: i32, bgra: &[u8]) {
        if bgra.len() != (w * h * 4) as usize {
            return;
        }
        BACK.with(|b| {
            let mut b = b.borrow_mut();
            if b.as_ref().map_or(true, |x| x.w != w || x.h != h) {
                *b = None;
                *b = back_for(w, h);
            }
            if let Some(back) = b.as_ref() {
                // SAFETY: the DIB holds exactly `w * h * 4` bytes (checked above).
                unsafe { std::ptr::copy_nonoverlapping(bgra.as_ptr(), back.bits, bgra.len()) };
            }
        });
        // SAFETY: our own live window.
        unsafe {
            InvalidateRect(self.hwnd, null(), 0);
        }
    }

    /// Client size, physical pixels.
    pub fn size(&self) -> (i32, i32) {
        // SAFETY: local out-parameter.
        unsafe {
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(self.hwnd, &mut r);
            (r.right - r.left, r.bottom - r.top)
        }
    }

    /// The window's id, for Macoz's window tools (animations, snapping).
    pub fn id(&self) -> macoz_core::window::WindowId {
        macoz_core::window::WindowId(self.hwnd as isize)
    }

    pub fn show(&self) {
        // SAFETY: our own window.
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            SetForegroundWindow(self.hwnd);
        }
    }

    pub fn dpi(&self) -> u32 {
        // SAFETY: our own window.
        unsafe { windows_sys::Win32::UI::HiDpi::GetDpiForWindow(self.hwnd).max(96) }
    }

    pub fn set_timer(&self, id: usize, ms: u32) {
        // SAFETY: our own window.
        unsafe {
            SetTimer(self.hwnd, id, ms, None);
        }
    }

    pub fn set_title(&self, title: &str) {
        let t = to_wide(title);
        // SAFETY: `t` outlives the call.
        unsafe {
            SetWindowTextW(self.hwnd, t.as_ptr());
        }
    }

    pub fn is_maximized(&self) -> bool {
        // SAFETY: our own window.
        unsafe { IsZoomed(self.hwnd) != 0 }
    }

    pub fn is_foreground(&self) -> bool {
        // SAFETY: no arguments.
        unsafe { GetForegroundWindow() == self.hwnd }
    }

    pub fn destroy(&self) {
        // SAFETY: our own window.
        unsafe {
            let _ = self.browser.Destroy();
            DestroyWindow(self.hwnd);
        }
    }
}

/// Let this process's controls draw dark. Windows has no documented switch for it; this uses
/// `uxtheme.dll`'s `SetPreferredAppMode` (ordinal 135, Windows 10 1903+), as many programs do.
/// If it is missing the call does nothing and the file view stays light.
fn allow_dark(dark: bool) {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let lib = to_wide("uxtheme.dll");
    // SAFETY: the function, when present, takes one int and returns one int; ordinal lookup
    // returns null when it is not there, which is checked.
    unsafe {
        let h = LoadLibraryW(lib.as_ptr());
        if h.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(h, 135usize as *const u8) {
            let set: unsafe extern "system" fn(i32) -> i32 = std::mem::transmute(f);
            set(if dark { 2 } else { 3 }); // ForceDark / ForceLight
        }
    }
}

/// Let one window draw dark (`AllowDarkModeForWindow`, `uxtheme.dll` ordinal 133; see
/// [`allow_dark`]). Does nothing where it is missing.
fn allow_dark_window(hwnd: HWND, dark: bool) {
    use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
    let lib = to_wide("uxtheme.dll");
    // SAFETY: as in `allow_dark`; the function takes a window and a BOOL.
    unsafe {
        let h = LoadLibraryW(lib.as_ptr());
        if h.is_null() {
            return;
        }
        if let Some(f) = GetProcAddress(h, 133usize as *const u8) {
            let set: unsafe extern "system" fn(HWND, i32) -> i32 = std::mem::transmute(f);
            set(hwnd, i32::from(dark));
        }
    }
}

/// Live acrylic behind the whole window, rounded corners and a dark or light frame.
fn glass(hwnd: HWND, light: bool) {
    use windows_sys::Win32::Graphics::Dwm::{
        DwmExtendFrameIntoClientArea, DwmSetWindowAttribute, DWMWA_SYSTEMBACKDROP_TYPE,
        DWMWA_USE_IMMERSIVE_DARK_MODE, DWMWA_WINDOW_CORNER_PREFERENCE,
    };
    use windows_sys::Win32::UI::Controls::MARGINS;
    // Glass only where the sidebar is: Windows' file view draws as if on an opaque window,
    // and on glass its background would come out see-through.
    let all = MARGINS {
        cxLeftWidth: GLASS_LEFT.with(|g| g.get()),
        cxRightWidth: 0,
        cyTopHeight: 0,
        cyBottomHeight: 0,
    };
    let set = |attr: i32, v: u32| {
        // SAFETY: `v` is a live 4-byte local.
        unsafe {
            DwmSetWindowAttribute(hwnd, attr as u32, &v as *const u32 as *const _, 4);
        }
    };
    // SAFETY: `all` is a live local.
    unsafe {
        DwmExtendFrameIntoClientArea(hwnd, &all);
    }
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, u32::from(!light));
    set(DWMWA_WINDOW_CORNER_PREFERENCE, 2);
    set(DWMWA_SYSTEMBACKDROP_TYPE, 3);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match msg {
        WM_NCCALCSIZE if wparam != 0 => {
            // No Windows title bar: the client area is the whole window. A maximized window
            // overhangs the screen by its frame, so pull that back in.
            if IsZoomed(hwnd) != 0 {
                let p = &mut *(lparam as *mut NCCALCSIZE_PARAMS);
                let dpi = windows_sys::Win32::UI::HiDpi::GetDpiForWindow(hwnd);
                let f = windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXFRAME, dpi)
                    + windows_sys::Win32::UI::HiDpi::GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi);
                p.rgrc[0].left += f;
                p.rgrc[0].top += f;
                p.rgrc[0].right -= f;
                p.rgrc[0].bottom -= f;
            }
            0
        }
        WM_NCHITTEST => {
            let mut pt = POINT {
                x: lo(lparam),
                y: hi(lparam),
            };
            ScreenToClient(hwnd, &mut pt);
            let mut r: RECT = std::mem::zeroed();
            GetClientRect(hwnd, &mut r);
            let edge = 6;
            if IsZoomed(hwnd) == 0 {
                let (l, t, rr, b) = (
                    pt.x < edge,
                    pt.y < edge,
                    pt.x >= r.right - edge,
                    pt.y >= r.bottom - edge,
                );
                let code = match (l, t, rr, b) {
                    (true, true, _, _) => HTTOPLEFT,
                    (_, true, true, _) => HTTOPRIGHT,
                    (true, _, _, true) => HTBOTTOMLEFT,
                    (_, _, true, true) => HTBOTTOMRIGHT,
                    (true, ..) => HTLEFT,
                    (_, true, ..) => HTTOP,
                    (_, _, true, _) => HTRIGHT,
                    (.., true) => HTBOTTOM,
                    _ => 0,
                };
                if code != 0 {
                    return code as LRESULT;
                }
            }
            let on_control = CONTROLS.with(|c| {
                c.borrow()
                    .iter()
                    .any(|c| pt.x >= c.left && pt.x < c.right && pt.y >= c.top && pt.y < c.bottom)
            });
            if pt.y < CAPTION_H.with(|c| c.get()) && !on_control {
                return HTCAPTION as LRESULT;
            }
            HTCLIENT as LRESULT
        }
        WM_ERASEBKGND => 1,
        WM_PAINT => {
            let mut ps: PAINTSTRUCT = std::mem::zeroed();
            let dc = BeginPaint(hwnd, &mut ps);
            BACK.with(|b| {
                if let Some(back) = b.borrow().as_ref() {
                    BitBlt(dc, 0, 0, back.w, back.h, back.dc, 0, 0, SRCCOPY);
                }
            });
            EndPaint(hwnd, &ps);
            0
        }
        WM_SIZE => {
            push(SurfaceEvent::Resized {
                width: lo(lparam),
                height: hi(lparam),
            });
            0
        }
        WM_MOUSEMOVE => {
            push(SurfaceEvent::PointerMove {
                x: lo(lparam),
                y: hi(lparam),
            });
            0
        }
        WM_LBUTTONDOWN => {
            windows_sys::Win32::UI::Input::KeyboardAndMouse::SetCapture(hwnd);
            push(SurfaceEvent::PointerDown {
                x: lo(lparam),
                y: hi(lparam),
            });
            0
        }
        WM_LBUTTONUP => {
            push(SurfaceEvent::Click {
                x: lo(lparam),
                y: hi(lparam),
                button: Button::Left,
            });
            windows_sys::Win32::UI::Input::KeyboardAndMouse::ReleaseCapture();
            0
        }
        WM_TIMER => {
            push(SurfaceEvent::Timer(wparam));
            0
        }
        WM_ACTIVATE => {
            push(SurfaceEvent::AppMessage(if (wparam & 0xFFFF) == 0 {
                FINDER_DEACTIVATED
            } else {
                FINDER_ACTIVATED
            }));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_SETTINGCHANGE => {
            glass(hwnd, crate::wm::system_prefers_light());
            push(SurfaceEvent::AppMessage(FINDER_THEME));
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CLOSE => {
            push(SurfaceEvent::CloseRequested);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// `SurfaceEvent::AppMessage` codes the Finder window sends itself.
pub const FINDER_ACTIVATED: u32 = 900;
pub const FINDER_DEACTIVATED: u32 = 901;
pub const FINDER_THEME: u32 = 902;
