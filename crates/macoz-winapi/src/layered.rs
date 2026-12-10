//! A per-pixel-alpha layered window: the surface the dock draws into.
//!
//! Why a layered window (`knowledge.md` #24): every pixel carries its own alpha, so the
//! rounded slab, the icons and their shadows composite exactly over whatever is behind,
//! and **fully transparent pixels let mouse clicks fall through** to the window underneath.
//! The dock can therefore be one wide window without blocking the desktop around it.
//!
//! The window is a tool window (no taskbar button), topmost, and never takes activation:
//! clicking the dock must not steal focus from the app the user is working in.
//!
//! Input and timer messages are queued as [`SurfaceEvent`]s and drained by the caller after
//! each pump, the same pattern as the shell's host window.

use std::cell::{Cell, RefCell};
use std::ptr::{null, null_mut};

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, SIZE, WPARAM};
use windows_sys::Win32::Graphics::Gdi::{
    CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, GetDC, ReleaseDC, SelectObject,
    AC_SRC_ALPHA, AC_SRC_OVER, BITMAPINFO, BITMAPINFOHEADER, BI_RGB, BLENDFUNCTION, DIB_RGB_COLORS,
    HBITMAP, HDC, HGDIOBJ,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::HiDpi::GetDpiForWindow;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    ReleaseCapture, SetCapture, TrackMouseEvent, TME_LEAVE, TRACKMOUSEEVENT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, KillTimer, LoadCursorW, PostQuitMessage,
    RegisterClassW, SetTimer, ShowWindow, UpdateLayeredWindow, IDC_ARROW, MA_NOACTIVATE, SW_HIDE,
    SW_SHOWNOACTIVATE, ULW_ALPHA, WM_APP, WM_CAPTURECHANGED, WM_CLOSE, WM_DESTROY,
    WM_DISPLAYCHANGE, WM_DPICHANGED, WM_DROPFILES, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE,
    WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_RBUTTONUP, WM_TIMER, WNDCLASSW, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};

use crate::handle::{OwnedWindow, RawHwnd, Sealed};
use crate::wide::to_wide;

const FRAME_TIMER: usize = 1;

/// `WM_MOUSELEAVE`. windows-sys files it under `Win32_UI_Controls`, a large feature to
/// enable for one constant; the value is fixed by the Win32 ABI.
const WM_MOUSELEAVE: u32 = 0x02A3;

/// Something that happened to the surface. Coordinates are client pixels (physical).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SurfaceEvent {
    PointerMove {
        x: i32,
        y: i32,
    },
    PointerLeave,
    /// The left button went down over the surface. The surface captures the pointer until
    /// the button comes up, so moves keep arriving (with coordinates that may lie outside
    /// the window) for a drag.
    PointerDown {
        x: i32,
        y: i32,
    },
    /// Pointer capture ended without our button-up (another window took it, Alt+Tab).
    CaptureLost,
    Click {
        x: i32,
        y: i32,
        button: Button,
    },
    /// The frame timer fired: advance animations.
    Frame,
    /// The mouse wheel turned over the surface: `delta` in 1/120ths of a notch (120 = one
    /// notch; positive = up), at client position (`x`, `y`).
    Wheel {
        delta: i32,
        x: i32,
        y: i32,
    },
    /// Another Macoz process posted `WM_APP + code` (see `post_to_surface`).
    AppMessage(u32),
    /// Files were dropped on the dock at this client position; read them with
    /// `take_dropped_files`.
    FilesDropped {
        x: i32,
        y: i32,
    },
    /// The shell reported a change in the Recycle Bin (`recycle_bin::RecycleBinWatch`).
    RecycleBinChanged,
    /// The window's client area changed size (Finder window): new width and height.
    Resized {
        width: i32,
        height: i32,
    },
    /// The window moved to a monitor with a different DPI, or the DPI changed.
    DpiChanged(u32),
    /// Resolution or monitor layout changed.
    DisplayChanged,
    /// A shell-hook notification (window created / destroyed / activated).
    ShellHook {
        code: u32,
        handle: isize,
    },
    /// Explorer restarted, discarding every appbar reservation (ours included).
    TaskbarCreated,
    /// Windows says something on our screen edge changed (the taskbar hid or showed, another
    /// appbar came or went): renegotiate the reservation.
    AppBarPositionChanged,
    /// The Windows taskbar moved (slid in or out of view). See `taskbar_watch`.
    TaskbarMoved,
    /// A timer from `LayeredWindow::set_timer` fired.
    Timer(usize),
    /// A full-screen app opened (`true`) or closed (`false`) on our monitor.
    FullscreenApp(bool),
    /// Someone asked the window to close (`WM_CLOSE`), e.g. the shell shutting down.
    CloseRequested,
    /// A key went down in an input window (`create_input`): virtual-key code and modifiers.
    Key {
        vk: u32,
        ctrl: bool,
        shift: bool,
        alt: bool,
    },
    /// A character was typed in an input window (after keyboard layout and IME).
    Char(char),
    /// An input window lost the foreground (the user clicked elsewhere or switched apps).
    Deactivated,
    /// A hotkey from `register_hotkey` was pressed.
    Hotkey(i32),
    /// The clipboard's contents changed (`watch_clipboard`).
    ClipboardChanged,
    /// Precision-touchpad reports arrived (`touchpad::take_frames`).
    Touchpad,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Button {
    Left,
    Right,
}

thread_local! {
    static EVENTS: RefCell<Vec<SurfaceEvent>> = const { RefCell::new(Vec::new()) };
    static SHELL_HOOK_MSG: Cell<u32> = const { Cell::new(0) };
    static TASKBAR_CREATED_MSG: Cell<u32> = const { Cell::new(0) };
    static TRACKING_LEAVE: Cell<bool> = const { Cell::new(false) };
    /// This process's surface takes keyboard focus (`create_input`).
    static ACTIVATABLE: Cell<bool> = const { Cell::new(false) };
    /// First half of a surrogate pair typed as two `WM_CHAR`s.
    static HIGH_SURROGATE: Cell<u16> = const { Cell::new(0) };
}

pub(crate) fn push(event: SurfaceEvent) {
    EVENTS.with(|e| {
        let mut queue = e.borrow_mut();
        // Coalesce what only matters once per drain. A modal loop (a popup menu) keeps
        // dispatching the frame timer while the surface cannot drain; without this, closing
        // a menu after a minute replayed ~3,400 queued frames back to back at full CPU.
        match event {
            SurfaceEvent::Frame if queue.contains(&SurfaceEvent::Frame) => {}
            SurfaceEvent::RecycleBinChanged if queue.contains(&SurfaceEvent::RecycleBinChanged) => {
            }
            SurfaceEvent::PointerMove { .. }
                if matches!(queue.last(), Some(SurfaceEvent::PointerMove { .. })) =>
            {
                if let Some(last) = queue.last_mut() {
                    *last = event;
                }
            }
            _ => queue.push(event),
        }
    });
}

thread_local! {
    static DROPPED: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// The paths of the files from the last `FilesDropped` event.
pub fn take_dropped_files() -> Vec<String> {
    DROPPED.with(|d| std::mem::take(&mut *d.borrow_mut()))
}

/// Take everything queued since the last call.
pub fn drain_events() -> Vec<SurfaceEvent> {
    EVENTS.with(|e| std::mem::take(&mut *e.borrow_mut()))
}

/// Report shell-hook messages (from `window_list::subscribe_to_shell_events`) as events.
pub fn watch_shell_hook(message: u32) {
    SHELL_HOOK_MSG.with(|m| m.set(message));
}

/// Report Explorer restarts (`taskbar::taskbar_created_message()`) as events.
pub fn watch_taskbar_created(message: u32) {
    TASKBAR_CREATED_MSG.with(|m| m.set(message));
}

/// Off-screen 32-bit DIB that `UpdateLayeredWindow` copies from.
struct Backbuffer {
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    bits: *mut u8,
    width: i32,
    height: i32,
}

impl Drop for Backbuffer {
    fn drop(&mut self) {
        // SAFETY: restore the original object before deleting, as GDI requires.
        unsafe {
            SelectObject(self.dc, self.old);
            DeleteObject(self.bitmap as HGDIOBJ);
            DeleteDC(self.dc);
        }
    }
}

thread_local! {
    static UI_TREE: RefCell<Option<crate::uia::SharedTree>> = const { RefCell::new(None) };
}

pub struct LayeredWindow {
    hwnd: HWND,
    back: RefCell<Option<Backbuffer>>,
    timer_on: Cell<bool>,
    shown: Cell<bool>,
    /// Hidden on purpose (`set_visible(false)`, a full-screen app): repaints must not bring
    /// it back.
    hidden: Cell<bool>,
}

impl Sealed for LayeredWindow {}

impl OwnedWindow for LayeredWindow {
    fn raw_hwnd(&self) -> RawHwnd {
        RawHwnd(self.hwnd)
    }
}

impl LayeredWindow {
    pub fn create(class_name: &str, title: &str) -> Result<Self> {
        Self::create_with(class_name, title, false)
    }

    /// A surface that takes keyboard focus when activated (Spotlight): it receives `Key`,
    /// `Char` and `Deactivated`, and clicking it activates it. Everything else matches `create`.
    pub fn create_input(class_name: &str, title: &str) -> Result<Self> {
        ACTIVATABLE.with(|a| a.set(true));
        Self::create_with(class_name, title, true)
    }

    fn create_with(class_name: &str, title: &str, activatable: bool) -> Result<Self> {
        let class = to_wide(class_name);
        let title = to_wide(title);
        // SAFETY: standard class registration and window creation; buffers outlive calls.
        let hwnd = unsafe {
            let hinstance = GetModuleHandleW(null());
            let mut wc: WNDCLASSW = std::mem::zeroed();
            wc.lpfnWndProc = Some(wndproc);
            wc.hInstance = hinstance;
            wc.lpszClassName = class.as_ptr();
            wc.hCursor = LoadCursorW(null_mut(), IDC_ARROW);
            if RegisterClassW(&wc) == 0 {
                bail!("RegisterClassW failed for {class_name}");
            }
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TOOLWINDOW
                    | WS_EX_TOPMOST
                    | if activatable { 0 } else { WS_EX_NOACTIVATE },
                class.as_ptr(),
                title.as_ptr(),
                WS_POPUP,
                0,
                0,
                1,
                1,
                null_mut(),
                null_mut(),
                hinstance,
                null(),
            )
        };
        if hwnd.is_null() {
            bail!("CreateWindowExW failed for the layered window");
        }
        Ok(Self {
            hwnd,
            back: RefCell::new(None),
            timer_on: Cell::new(false),
            shown: Cell::new(false),
            hidden: Cell::new(false),
        })
    }

    /// Accept files dropped from Explorer, the desktop and other apps (`FilesDropped`).
    ///
    /// When Macoz runs elevated and Explorer does not, UI Privilege Isolation silently drops
    /// the messages a drop is made of, so they are let through explicitly.
    pub fn accept_dropped_files(&self) {
        use windows_sys::Win32::UI::Shell::DragAcceptFiles;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            ChangeWindowMessageFilterEx, MSGFLT_ALLOW,
        };
        /// `WM_COPYGLOBALDATA`: undocumented, but part of every drag from a lower-privilege app.
        const WM_COPYGLOBALDATA: u32 = 0x0049;
        // SAFETY: our own live window; a null CHANGEFILTERSTRUCT is permitted.
        unsafe {
            DragAcceptFiles(self.hwnd, 1);
            for message in [WM_DROPFILES, WM_COPYGLOBALDATA] {
                ChangeWindowMessageFilterEx(self.hwnd, message, MSGFLT_ALLOW, null_mut());
            }
        }
    }

    /// Effective DPI of the monitor the window is on.
    pub fn dpi(&self) -> u32 {
        // SAFETY: our own live window.
        let dpi = unsafe { GetDpiForWindow(self.hwnd) };
        if dpi == 0 {
            macoz_core::geometry::BASE_DPI
        } else {
            dpi
        }
    }

    /// Put `pixels` on screen at (`x`, `y`) with size `width` × `height`.
    ///
    /// `pixels` is **premultiplied BGRA**, top-down, `width * height * 4` bytes: exactly
    /// what `UpdateLayeredWindow` blends with `ULW_ALPHA`. Positioning and pixel update
    /// happen in one call, so the window never shows a frame at the wrong place.
    pub fn present(&self, x: i32, y: i32, width: i32, height: i32, pixels: &[u8]) -> Result<()> {
        if width <= 0 || height <= 0 {
            bail!("refusing to present an empty surface");
        }
        if self.hidden.get() {
            return Ok(()); // nothing to draw to while hidden; `set_visible(true)` + a frame follows
        }
        let expected = width as usize * height as usize * 4;
        if pixels.len() != expected {
            bail!(
                "pixel buffer is {} bytes, expected {expected}",
                pixels.len()
            );
        }

        let mut back = self.back.borrow_mut();
        let stale = match back.as_ref() {
            Some(b) => b.width != width || b.height != height,
            None => true,
        };
        if stale {
            *back = None; // drop the old DIB before making the new one
            *back = Some(create_backbuffer(width, height)?);
        }
        let b = back.as_ref().expect("backbuffer was just created");

        // SAFETY: the DIB holds exactly `expected` bytes (checked above) and is not aliased.
        unsafe {
            std::ptr::copy_nonoverlapping(pixels.as_ptr(), b.bits, expected);

            let screen = GetDC(null_mut());
            let position = POINT { x, y };
            let size = SIZE {
                cx: width,
                cy: height,
            };
            let source = POINT { x: 0, y: 0 };
            let blend = BLENDFUNCTION {
                BlendOp: AC_SRC_OVER as u8,
                BlendFlags: 0,
                SourceConstantAlpha: 255,
                AlphaFormat: AC_SRC_ALPHA as u8,
            };
            let ok = UpdateLayeredWindow(
                self.hwnd, screen, &position, &size, b.dc, &source, 0, &blend, ULW_ALPHA,
            );
            ReleaseDC(null_mut(), screen);
            if ok == 0 {
                bail!("UpdateLayeredWindow failed");
            }
            // Only on the first frame: showing an appbar window on every frame generates
            // position notifications for nothing.
            if !self.shown.replace(true) {
                ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
            }
        }
        Ok(())
    }

    /// Run the ~60 Hz frame timer while something animates; stop it when nothing does, so an
    /// idle dock costs no CPU (`knowledge.md` §10: no polling faster than 1 s at rest).
    /// Hide or show the surface without destroying it (full-screen apps, for instance).
    pub fn set_visible(&self, visible: bool) {
        // SAFETY: our own live window.
        unsafe {
            ShowWindow(self.hwnd, if visible { SW_SHOWNOACTIVATE } else { SW_HIDE });
        }
        self.shown.set(visible);
        self.hidden.set(!visible);
    }

    /// Describe this window to screen readers (UI Automation). The owner keeps the tree up to
    /// date after each repaint; see `uia`.
    pub fn set_accessibility(&self, tree: crate::uia::SharedTree) {
        UI_TREE.with(|t| *t.borrow_mut() = Some(tree));
    }

    /// Put the window at the very bottom of the stacking order and out of the topmost band, so every
    /// program's window sits above it (the desktop surface). Call after each `present`, since showing
    /// a window can raise it.
    pub fn send_to_bottom(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_BOTTOM, HWND_NOTOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        // SAFETY: our own live window.
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_NOTOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
            SetWindowPos(
                self.hwnd,
                HWND_BOTTOM,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Let mouse clicks fall through the surface to whatever is under it (the snap ghost).
    pub fn set_click_through(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetWindowLongPtrW, SetWindowLongPtrW, GWL_EXSTYLE, WS_EX_TRANSPARENT,
        };
        // SAFETY: our own live window.
        unsafe {
            let ex = GetWindowLongPtrW(self.hwnd, GWL_EXSTYLE);
            SetWindowLongPtrW(self.hwnd, GWL_EXSTYLE, ex | WS_EX_TRANSPARENT as isize);
        }
    }

    /// Stop holding the pointer (it is captured while the left button is down over the surface),
    /// so another window can take the press, as when a drag is handed to the window underneath.
    pub fn release_capture(&self) {
        // SAFETY: no arguments; releases only this thread's capture.
        unsafe {
            ReleaseCapture();
        }
    }

    /// Put the surface at the top of the topmost band (above another of our surfaces it must
    /// cover), without activating it.
    pub fn raise(&self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SetWindowPos, HWND_TOPMOST, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE,
        };
        // SAFETY: our own live window.
        unsafe {
            SetWindowPos(
                self.hwnd,
                HWND_TOPMOST,
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
            );
        }
    }

    /// Allow `present` to draw again after `set_visible(false)`, without showing anything yet:
    /// the next `present` puts the new frame up and shows the window in one step, so the old
    /// frame never flashes.
    pub fn unhide(&self) {
        self.hidden.set(false);
    }

    /// Show the surface and take the foreground so it receives typing (input windows). Works
    /// right after a hotkey, which counts as the user's input.
    pub fn activate(&self) {
        use windows_sys::Win32::System::Threading::GetCurrentThreadId;
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::SetFocus;
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            GetForegroundWindow, GetWindowThreadProcessId, SetForegroundWindow, SW_SHOW,
        };
        // SAFETY: our own live window; the thread-input attach is undone before returning.
        unsafe {
            ShowWindow(self.hwnd, SW_SHOW);
            if SetForegroundWindow(self.hwnd) == 0 {
                // Windows refuses when another thread owns the foreground; borrow its input queue
                // for the moment it takes to ask again.
                let front = GetForegroundWindow();
                let their = GetWindowThreadProcessId(front, null_mut());
                let ours = GetCurrentThreadId();
                if their != 0 && their != ours {
                    windows_sys::Win32::System::Threading::AttachThreadInput(ours, their, 1);
                    SetForegroundWindow(self.hwnd);
                    windows_sys::Win32::System::Threading::AttachThreadInput(ours, their, 0);
                }
            }
            if self.hwnd != GetForegroundWindow() {
                // Last resort: a synthetic Alt tap makes Windows treat us as having had input.
                use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                    keybd_event, KEYEVENTF_KEYUP, VK_MENU,
                };
                keybd_event(VK_MENU as u8, 0, 0, 0);
                SetForegroundWindow(self.hwnd);
                keybd_event(VK_MENU as u8, 0, KEYEVENTF_KEYUP, 0);
            }
            SetFocus(self.hwnd);
        }
        self.shown.set(true);
        self.hidden.set(false);
    }

    /// Is this window the foreground window?
    pub fn is_foreground(&self) -> bool {
        // SAFETY: plain query.
        unsafe { windows_sys::Win32::UI::WindowsAndMessaging::GetForegroundWindow() == self.hwnd }
    }

    /// Receive `SurfaceEvent::Hotkey(id)` for this combination (`mods`: 1 Alt, 2 Ctrl, 4 Shift,
    /// 8 Win). Fails if another program owns it.
    pub fn register_hotkey(&self, id: i32, mods: u32, vk: u32) -> Result<()> {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_NOREPEAT};
        // SAFETY: our own window.
        let ok = unsafe { RegisterHotKey(self.hwnd, id, mods | MOD_NOREPEAT, vk) };
        if ok == 0 {
            bail!("RegisterHotKey failed (mods {mods:#x}, key {vk:#x}): already taken?");
        }
        Ok(())
    }

    pub fn unregister_hotkey(&self, id: i32) {
        use windows_sys::Win32::UI::Input::KeyboardAndMouse::UnregisterHotKey;
        // SAFETY: our own window; an unknown id is harmless.
        unsafe {
            UnregisterHotKey(self.hwnd, id);
        }
    }

    /// Receive `SurfaceEvent::ClipboardChanged` whenever the clipboard changes.
    pub fn watch_clipboard(&self) -> bool {
        // SAFETY: our own window.
        unsafe {
            windows_sys::Win32::System::DataExchange::AddClipboardFormatListener(self.hwnd) != 0
        }
    }

    /// Fire `SurfaceEvent::Timer(id)` every `interval_ms` until `kill_timer(id)`.
    /// `id` must not be 1, which the frame timer uses.
    pub fn set_timer(&self, id: usize, interval_ms: u32) {
        debug_assert_ne!(id, FRAME_TIMER);
        // SAFETY: our own window.
        unsafe {
            SetTimer(self.hwnd, id, interval_ms, None);
        }
    }

    pub fn kill_timer(&self, id: usize) {
        // SAFETY: our own window; killing an unknown id is harmless.
        unsafe {
            KillTimer(self.hwnd, id);
        }
    }

    pub fn set_animating(&self, on: bool) {
        if on == self.timer_on.get() {
            return;
        }
        // SAFETY: our own window and timer id.
        unsafe {
            if on {
                SetTimer(self.hwnd, FRAME_TIMER, 16, None);
            } else {
                KillTimer(self.hwnd, FRAME_TIMER);
            }
        }
        self.timer_on.set(on);
    }
}

impl Drop for LayeredWindow {
    fn drop(&mut self) {
        self.back.borrow_mut().take();
        // SAFETY: our own window, destroyed once.
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

fn create_backbuffer(width: i32, height: i32) -> Result<Backbuffer> {
    // SAFETY: standard DIB section creation; every handle is released by `Backbuffer::drop`.
    unsafe {
        let screen = GetDC(null_mut());
        let dc = CreateCompatibleDC(screen);
        ReleaseDC(null_mut(), screen);
        if dc.is_null() {
            bail!("CreateCompatibleDC failed");
        }
        let mut info: BITMAPINFO = std::mem::zeroed();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // top-down, matching the renderer's row order
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB,
            ..std::mem::zeroed()
        };
        let mut bits: *mut core::ffi::c_void = null_mut();
        let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        if bitmap.is_null() || bits.is_null() {
            DeleteDC(dc);
            bail!("CreateDIBSection failed for {width}x{height}");
        }
        let old = SelectObject(dc, bitmap as HGDIOBJ);
        Ok(Backbuffer {
            dc,
            bitmap,
            old,
            bits: bits as *mut u8,
            width,
            height,
        })
    }
}

fn low_word_signed(lparam: LPARAM) -> i32 {
    (lparam & 0xFFFF) as u16 as i16 as i32
}

fn high_word_signed(lparam: LPARAM) -> i32 {
    ((lparam >> 16) & 0xFFFF) as u16 as i16 as i32
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    let shell_hook = SHELL_HOOK_MSG.with(|m| m.get());
    if msg != 0 && msg == shell_hook {
        push(SurfaceEvent::ShellHook {
            code: wparam as u32,
            handle: lparam,
        });
        return 0;
    }
    let taskbar_created = TASKBAR_CREATED_MSG.with(|m| m.get());
    if msg != 0 && msg == taskbar_created {
        push(SurfaceEvent::TaskbarCreated);
        return 0;
    }

    match msg {
        WM_MOUSEMOVE => {
            if !TRACKING_LEAVE.with(|t| t.get()) {
                let mut track = TRACKMOUSEEVENT {
                    cbSize: std::mem::size_of::<TRACKMOUSEEVENT>() as u32,
                    dwFlags: TME_LEAVE,
                    hwndTrack: hwnd,
                    dwHoverTime: 0,
                };
                if TrackMouseEvent(&mut track) != 0 {
                    TRACKING_LEAVE.with(|t| t.set(true));
                }
            }
            push(SurfaceEvent::PointerMove {
                x: low_word_signed(lparam),
                y: high_word_signed(lparam),
            });
            0
        }
        WM_MOUSELEAVE => {
            TRACKING_LEAVE.with(|t| t.set(false));
            push(SurfaceEvent::PointerLeave);
            0
        }
        WM_LBUTTONDOWN => {
            SetCapture(hwnd);
            push(SurfaceEvent::PointerDown {
                x: low_word_signed(lparam),
                y: high_word_signed(lparam),
            });
            0
        }
        WM_LBUTTONUP | WM_RBUTTONUP => {
            push(SurfaceEvent::Click {
                x: low_word_signed(lparam),
                y: high_word_signed(lparam),
                button: if msg == WM_LBUTTONUP {
                    Button::Left
                } else {
                    Button::Right
                },
            });
            if msg == WM_LBUTTONUP {
                // Pushed after the click, so a drag ends with its drop, not a cancel.
                ReleaseCapture();
            }
            0
        }
        WM_MOUSEWHEEL => {
            use windows_sys::Win32::Foundation::POINT;
            use windows_sys::Win32::Graphics::Gdi::ScreenToClient;
            let mut at = POINT {
                x: low_word_signed(lparam),
                y: high_word_signed(lparam),
            };
            ScreenToClient(hwnd, &mut at);
            let raw = ((wparam >> 16) & 0xFFFF) as u16 as i16;
            push(SurfaceEvent::Wheel {
                delta: i32::from(raw),
                x: at.x,
                y: at.y,
            });
            0
        }
        m if (WM_APP + 10..WM_APP + 20).contains(&m) => {
            push(SurfaceEvent::AppMessage(m - WM_APP));
            0
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_GETOBJECT => {
            let tree = UI_TREE.with(|t| t.borrow().clone());
            match tree.and_then(|t| crate::uia::answer(&t, hwnd as isize, wparam, lparam)) {
                Some(r) => r,
                None => DefWindowProcW(hwnd, msg, wparam, lparam),
            }
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_INPUT => {
            crate::touchpad::on_input(lparam);
            push(SurfaceEvent::Touchpad);
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        WM_CAPTURECHANGED => {
            push(SurfaceEvent::CaptureLost);
            0
        }
        // Clicking the dock must never take focus away from the user's app. An input window
        // (Spotlight) is the exception: it needs the focus to receive typing.
        WM_MOUSEACTIVATE => {
            if ACTIVATABLE.with(|a| a.get()) {
                windows_sys::Win32::UI::WindowsAndMessaging::MA_ACTIVATE as LRESULT
            } else {
                MA_NOACTIVATE as LRESULT
            }
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_KEYDOWN
        | windows_sys::Win32::UI::WindowsAndMessaging::WM_SYSKEYDOWN => {
            use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
                GetKeyState, VK_CONTROL, VK_MENU, VK_SHIFT,
            };
            let held = |vk: u16| GetKeyState(i32::from(vk)) < 0;
            push(SurfaceEvent::Key {
                vk: wparam as u32,
                ctrl: held(VK_CONTROL),
                shift: held(VK_SHIFT),
                alt: held(VK_MENU),
            });
            // Letters and the like still reach `WM_CHAR` through `DefWindowProc`'s translation.
            DefWindowProcW(hwnd, msg, wparam, lparam)
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_CHAR => {
            let unit = wparam as u16;
            if (0xD800..0xDC00).contains(&unit) {
                HIGH_SURROGATE.with(|h| h.set(unit));
            } else {
                let ch = if (0xDC00..0xE000).contains(&unit) {
                    let high = HIGH_SURROGATE.with(|h| h.replace(0));
                    char::decode_utf16([high, unit]).next().and_then(|r| r.ok())
                } else {
                    char::from_u32(u32::from(unit))
                };
                // Control characters (Backspace, Enter, Esc, Tab) arrive as `Key` instead.
                if let Some(c) = ch.filter(|c| !c.is_control()) {
                    push(SurfaceEvent::Char(c));
                }
            }
            0
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_ACTIVATE => {
            if (wparam & 0xFFFF) == 0 {
                push(SurfaceEvent::Deactivated);
            }
            0
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_HOTKEY => {
            push(SurfaceEvent::Hotkey(wparam as i32));
            0
        }
        windows_sys::Win32::UI::WindowsAndMessaging::WM_CLIPBOARDUPDATE => {
            push(SurfaceEvent::ClipboardChanged);
            0
        }
        WM_TIMER if wparam == FRAME_TIMER => {
            push(SurfaceEvent::Frame);
            0
        }
        WM_TIMER => {
            push(SurfaceEvent::Timer(wparam));
            0
        }
        WM_DPICHANGED => {
            push(SurfaceEvent::DpiChanged((wparam & 0xFFFF) as u32));
            0
        }
        WM_DISPLAYCHANGE => {
            push(SurfaceEvent::DisplayChanged);
            0
        }
        WM_DROPFILES => {
            use windows_sys::Win32::UI::Shell::{DragFinish, DragQueryFileW, DragQueryPoint};
            let hdrop = wparam as windows_sys::Win32::UI::Shell::HDROP;
            // SAFETY: `hdrop` is the drop handle Windows put in this message; it is released
            // with `DragFinish` below and not used afterwards. Buffers are sized by the
            // length each query reports.
            unsafe {
                let mut at = std::mem::zeroed();
                DragQueryPoint(hdrop, &mut at);
                let count = DragQueryFileW(hdrop, u32::MAX, std::ptr::null_mut(), 0);
                let mut paths = Vec::new();
                for i in 0..count {
                    let len = DragQueryFileW(hdrop, i, std::ptr::null_mut(), 0) as usize;
                    let mut buf = vec![0u16; len + 1];
                    let got = DragQueryFileW(hdrop, i, buf.as_mut_ptr(), buf.len() as u32) as usize;
                    paths.push(String::from_utf16_lossy(&buf[..got]));
                }
                DragFinish(hdrop);
                DROPPED.with(|d| *d.borrow_mut() = paths);
                push(SurfaceEvent::FilesDropped { x: at.x, y: at.y });
            }
            0
        }
        crate::recycle_bin::WM_RECYCLE_BIN_CHANGED => {
            push(SurfaceEvent::RecycleBinChanged);
            0
        }
        crate::appbar::WM_APPBAR_CALLBACK => {
            // ABN_STATECHANGE (0) and ABN_POSCHANGED (1) both mean "renegotiate";
            // ABN_FULLSCREENAPP (2) carries open/closed in lParam.
            match wparam as u32 {
                0 | 1 => push(SurfaceEvent::AppBarPositionChanged),
                2 => push(SurfaceEvent::FullscreenApp(lparam != 0)),
                _ => {}
            }
            0
        }
        WM_CLOSE => {
            push(SurfaceEvent::CloseRequested);
            0
        }
        WM_DESTROY => {
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, msg, wparam, lparam),
    }
}

/// Post `WM_APP + code` to the first top-level window of `class_name` (another Macoz surface).
/// False if there is no such window. Used by the bar to open a panel.
/// Let the process that owns `class_name`'s window take the foreground once. Call from a process
/// that just received the user's click, right before asking that window to open.
pub fn allow_foreground_for(class_name: &str) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId,
    };
    let class = to_wide(class_name);
    // SAFETY: `class` is NUL-terminated; null results are handled.
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), null());
        if hwnd.is_null() {
            return;
        }
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, &mut pid);
        if pid != 0 {
            AllowSetForegroundWindow(pid);
        }
    }
}

pub fn post_to_surface(class_name: &str, code: u32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{FindWindowW, PostMessageW};
    let class = to_wide(class_name);
    // SAFETY: `class` is NUL-terminated and outlives the call; a null result is handled.
    unsafe {
        let hwnd = FindWindowW(class.as_ptr(), null());
        !hwnd.is_null() && PostMessageW(hwnd, WM_APP + code, 0, 0) != 0
    }
}
