//! Moving, sizing and recolouring *other* programs' windows (`plan.md` Phase 5).
//!
//! No injection and no low-level hooks: placement is `SetWindowPos`, colours are
//! `DwmSetWindowAttribute`, and "the user started dragging a window" is a WinEvent
//! (`EVENT_SYSTEM_MOVESIZESTART`), which Windows delivers to us out of context and which
//! anti-cheat software does not treat as an input hook.

use std::cell::Cell;

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{HWND, RECT};
use windows_sys::Win32::Graphics::Dwm::{
    DwmGetWindowAttribute, DwmSetWindowAttribute, DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR,
    DWMWA_CLOAKED, DWMWA_EXTENDED_FRAME_BOUNDS, DWMWA_TEXT_COLOR, DWMWA_WINDOW_CORNER_PREFERENCE,
};
use windows_sys::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetAncestor, GetClassNameW, GetForegroundWindow, GetWindowLongPtrW, GetWindowRect, IsIconic,
    IsWindowVisible, IsZoomed, PostMessageW, SetWindowPos, ShowWindow, EVENT_SYSTEM_MOVESIZEEND,
    EVENT_SYSTEM_MOVESIZESTART, GA_ROOT, GWL_EXSTYLE, GWL_STYLE, SWP_NOACTIVATE, SWP_NOOWNERZORDER,
    SWP_NOZORDER, SW_RESTORE, WINEVENT_OUTOFCONTEXT, WM_APP, WS_CAPTION, WS_EX_TOOLWINDOW,
    WS_THICKFRAME,
};

use macoz_core::geometry::Rect;
use macoz_core::window::WindowId;

use crate::handle::OwnedWindow;
use crate::wide::to_wide;

/// The host window gets `WM_APP + MOVE_START` / `+ MOVE_END` (as `SurfaceEvent::AppMessage`)
/// when a window starts or stops being dragged or resized by the user.
pub const MOVE_START: u32 = 18;
pub const MOVE_END: u32 = 19;

fn hwnd_of(id: WindowId) -> HWND {
    id.0 as HWND
}

fn from_win(r: RECT) -> Rect {
    Rect::new(r.left, r.top, r.right, r.bottom)
}

/// What Windows lets us do to a window's corners.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Corners {
    /// Let the system decide.
    Default,
    Square,
    Round,
    RoundSmall,
}

/// Colours for a window's title bar and border, as `0x00BBGGRR` (`COLORREF`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chrome {
    pub caption: Option<u32>,
    pub text: Option<u32>,
    pub border: Option<u32>,
    pub corners: Option<Corners>,
}

/// Is this a window a person would snap: visible, not minimized, not cloaked, resizable with
/// a title bar, not a tool window, and not one of the shell's own surfaces?
pub fn snappable(id: WindowId) -> bool {
    let hwnd = hwnd_of(id);
    // SAFETY: a stale HWND makes every call fail harmlessly; `buf`/`cloaked` are locals.
    unsafe {
        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return false;
        }
        let mut cloaked = 0u32;
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED as u32,
            &mut cloaked as *mut u32 as *mut _,
            4,
        );
        if cloaked != 0 {
            return false;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE) as u32;
        let ex = GetWindowLongPtrW(hwnd, GWL_EXSTYLE) as u32;
        if style & WS_THICKFRAME == 0
            || style & WS_CAPTION != WS_CAPTION
            || ex & WS_EX_TOOLWINDOW != 0
        {
            return false;
        }
        let mut buf = [0u16; 64];
        let n = GetClassNameW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        let class = String::from_utf16_lossy(&buf[..n.max(0) as usize]);
        !matches!(
            class.as_str(),
            "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd"
        ) && !class.starts_with("Macoz")
    }
}

/// The window the user is working in, if it is one we would snap.
pub fn foreground_snappable() -> Option<WindowId> {
    // SAFETY: no arguments; a null result is handled.
    let hwnd = unsafe { GetForegroundWindow() };
    if hwnd.is_null() {
        return None;
    }
    let id = WindowId(hwnd as isize);
    snappable(id).then_some(id)
}

/// The window's visible rectangle in screen pixels: what the eye sees, without the invisible
/// resize borders Windows 11 adds around most windows.
pub fn visible_rect(id: WindowId) -> Option<Rect> {
    let hwnd = hwnd_of(id);
    // SAFETY: `r` is a local out-parameter of the size the attribute expects.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        let hr = DwmGetWindowAttribute(
            hwnd,
            DWMWA_EXTENDED_FRAME_BOUNDS as u32,
            &mut r as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        );
        if hr == 0 {
            return Some(from_win(r));
        }
        (GetWindowRect(hwnd, &mut r) != 0).then(|| from_win(r))
    }
}

pub fn is_maximized(id: WindowId) -> bool {
    // SAFETY: a stale HWND returns false.
    unsafe { IsZoomed(hwnd_of(id)) != 0 }
}

/// Put the window's *visible* rectangle at `target`. Restores it first if it is maximized, then
/// widens the request by the invisible borders so the pixels line up with its neighbours.
pub fn place(id: WindowId, target: Rect) -> bool {
    let hwnd = hwnd_of(id);
    // SAFETY: a stale HWND makes these calls fail harmlessly; `outer` is a local.
    unsafe {
        if IsZoomed(hwnd) != 0 || IsIconic(hwnd) != 0 {
            ShowWindow(hwnd, SW_RESTORE);
        }
        let mut outer: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut outer) == 0 {
            return false;
        }
        let outer = from_win(outer);
        let visible = visible_rect(id).unwrap_or(outer);
        // Invisible border on each side: how far the outer frame pokes out of the visible one.
        let want = Rect::new(
            target.left - (visible.left - outer.left),
            target.top - (visible.top - outer.top),
            target.right + (outer.right - visible.right),
            target.bottom + (outer.bottom - visible.bottom),
        );
        let flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
        // Twice: the first call can resize on the old monitor's DPI, the second settles it.
        for _ in 0..2 {
            if SetWindowPos(
                hwnd,
                std::ptr::null_mut(),
                want.left,
                want.top,
                want.width(),
                want.height(),
                flags,
            ) == 0
            {
                return false;
            }
        }
        true
    }
}

/// Apply title-bar colours and corner style to another program's window. Windows 11 only;
/// other builds reject the attributes and this returns false.
pub fn set_chrome(id: WindowId, chrome: Chrome) -> bool {
    let hwnd = hwnd_of(id);
    let mut ok = true;
    let mut set = |attr: i32, value: u32| {
        // SAFETY: `value` is a live local of the 4 bytes these attributes take.
        let hr = unsafe {
            DwmSetWindowAttribute(hwnd, attr as u32, &value as *const u32 as *const _, 4)
        };
        ok &= hr == 0;
    };
    if let Some(c) = chrome.caption {
        set(DWMWA_CAPTION_COLOR, c);
    }
    if let Some(c) = chrome.text {
        set(DWMWA_TEXT_COLOR, c);
    }
    if let Some(c) = chrome.border {
        set(DWMWA_BORDER_COLOR, c);
    }
    if let Some(k) = chrome.corners {
        set(
            DWMWA_WINDOW_CORNER_PREFERENCE,
            match k {
                Corners::Default => 0,
                Corners::Square => 1,
                Corners::Round => 2,
                Corners::RoundSmall => 3,
            },
        );
    }
    ok
}

/// A window backdrop (`DWMWA_SYSTEMBACKDROP_TYPE`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Backdrop {
    /// The program's own choice.
    Auto,
    Mica,
    Acrylic,
    Tabbed,
}

/// Ask DWM to draw `backdrop` behind the window's frame. Windows 11 22H2 and later; elsewhere
/// the call fails and this returns false. Some programs paint over it; that is theirs to do.
pub fn set_backdrop(id: WindowId, backdrop: Backdrop) -> bool {
    use windows_sys::Win32::Graphics::Dwm::DWMWA_SYSTEMBACKDROP_TYPE;
    let value: u32 = match backdrop {
        Backdrop::Auto => 0,
        Backdrop::Mica => 2,
        Backdrop::Acrylic => 3,
        Backdrop::Tabbed => 4,
    };
    // SAFETY: `value` is a live 4-byte local.
    unsafe {
        DwmSetWindowAttribute(
            hwnd_of(id),
            DWMWA_SYSTEMBACKDROP_TYPE as u32,
            &value as *const u32 as *const _,
            4,
        ) == 0
    }
}

/// Draw the window's frame controls for a dark or light title bar.
pub fn set_dark_frame(id: WindowId, dark: bool) -> bool {
    use windows_sys::Win32::Graphics::Dwm::DWMWA_USE_IMMERSIVE_DARK_MODE;
    let value = u32::from(dark);
    // SAFETY: `value` is a live 4-byte local.
    unsafe {
        DwmSetWindowAttribute(
            hwnd_of(id),
            DWMWA_USE_IMMERSIVE_DARK_MODE as u32,
            &value as *const u32 as *const _,
            4,
        ) == 0
    }
}

/// `DWMWA_COLOR_DEFAULT`: hand a colour back to the system.
pub const COLOR_DEFAULT: u32 = 0xFFFF_FFFF;

/// Pack `r,g,b` the way DWM wants it.
pub const fn colorref(r: u8, g: u8, b: u8) -> u32 {
    (b as u32) << 16 | (g as u32) << 8 | r as u32
}

thread_local! {
    static HOST: Cell<isize> = const { Cell::new(0) };
    static DRAGGED: Cell<isize> = const { Cell::new(0) };
}

/// The window being dragged or resized right now (between `MOVE_START` and `MOVE_END`).
pub fn dragged() -> Option<WindowId> {
    let h = DRAGGED.with(|d| d.get());
    (h != 0).then_some(WindowId(h))
}

/// Tells `host` when someone starts and stops dragging or resizing a window.
pub struct MoveWatch {
    hook: HWINEVENTHOOK,
}

impl MoveWatch {
    pub fn start(host: &impl OwnedWindow) -> Result<Self> {
        HOST.with(|h| h.set(host.raw_hwnd().0 as isize));
        // SAFETY: the callback only reads thread-locals and posts a message; the hook is
        // removed on drop.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_SYSTEM_MOVESIZESTART,
                EVENT_SYSTEM_MOVESIZEEND,
                std::ptr::null_mut(),
                Some(on_move_size),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_null() {
            bail!("SetWinEventHook failed for window moves");
        }
        Ok(Self { hook })
    }
}

impl Drop for MoveWatch {
    fn drop(&mut self) {
        // SAFETY: our own hook, removed once.
        unsafe {
            UnhookWinEvent(self.hook);
        }
    }
}

unsafe extern "system" fn on_move_size(
    _hook: HWINEVENTHOOK,
    event: u32,
    hwnd: HWND,
    _id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    let host = HOST.with(|h| h.get()) as HWND;
    if host.is_null() {
        return;
    }
    if event == EVENT_SYSTEM_MOVESIZESTART {
        let root = GetAncestor(hwnd, GA_ROOT);
        DRAGGED.with(|d| d.set(if root.is_null() { hwnd } else { root } as isize));
        PostMessageW(host, WM_APP + MOVE_START, 0, 0);
    } else {
        PostMessageW(host, WM_APP + MOVE_END, 0, 0);
    }
}

/// Clear the remembered dragged window (after handling `MOVE_END`).
pub fn forget_dragged() {
    DRAGGED.with(|d| d.set(0));
}

/// A top-level window by its class name (used by tests and the harness).
pub fn find_by_class(class_name: &str) -> Option<WindowId> {
    use windows_sys::Win32::UI::WindowsAndMessaging::FindWindowW;
    let class = to_wide(class_name);
    // SAFETY: `class` is NUL-terminated and outlives the call.
    let hwnd = unsafe { FindWindowW(class.as_ptr(), std::ptr::null()) };
    (!hwnd.is_null()).then_some(WindowId(hwnd as isize))
}

/// Windows' own "snap windows when dragged to the edge" (Settings > Multitasking). Our ghost and
/// Windows' own would fight, so the window manager turns Windows' off while it runs and puts it
/// back on exit. Not persisted (no `SPIF_UPDATEINIFILE`), so a crash is undone at the next sign-in.
pub struct NativeSnap {
    was_on: bool,
}

impl NativeSnap {
    /// Turn Windows' edge snapping off, remembering whether it was on.
    pub fn suspend() -> Self {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_GETWINARRANGING, SPI_SETWINARRANGING,
        };
        let mut on: i32 = 0;
        // SAFETY: `on` is a local BOOL out-parameter; the set call passes a plain flag value.
        unsafe {
            SystemParametersInfoW(SPI_GETWINARRANGING, 0, &mut on as *mut i32 as *mut _, 0);
            if on != 0 {
                SystemParametersInfoW(SPI_SETWINARRANGING, 0, std::ptr::null_mut(), 0);
            }
        }
        Self { was_on: on != 0 }
    }
}

impl Drop for NativeSnap {
    fn drop(&mut self) {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            SystemParametersInfoW, SPI_SETWINARRANGING,
        };
        if self.was_on {
            // SAFETY: the "on" value is the pointer-sized integer 1, as the API documents.
            unsafe {
                SystemParametersInfoW(SPI_SETWINARRANGING, 1, 1 as *mut _, 0);
            }
        }
    }
}

/// `WM_APP + LOCATION_CHANGED`: the tracked window moved or resized (see [`LocationWatch`]).
pub const LOCATION_CHANGED: u32 = 16;

/// The three buttons of a window's title bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SysCommand {
    Close,
    Minimize,
    /// Maximize, or restore if it already is.
    Zoom,
}

/// Do what the title-bar button does, by asking the window (`WM_SYSCOMMAND`), the way every
/// program expects. No injection.
pub fn sys_command(id: WindowId, cmd: SysCommand) -> bool {
    const SC_CLOSE: usize = 0xF060;
    const SC_MINIMIZE: usize = 0xF020;
    const SC_MAXIMIZE: usize = 0xF030;
    const SC_RESTORE: usize = 0xF120;
    let code = match cmd {
        SysCommand::Close => SC_CLOSE,
        SysCommand::Minimize => SC_MINIMIZE,
        SysCommand::Zoom if is_maximized(id) => SC_RESTORE,
        SysCommand::Zoom => SC_MAXIMIZE,
    };
    // SAFETY: a stale HWND makes the post fail harmlessly.
    unsafe {
        PostMessageW(
            hwnd_of(id),
            windows_sys::Win32::UI::WindowsAndMessaging::WM_SYSCOMMAND,
            code,
            0,
        ) != 0
    }
}

/// Move `id` by (`dx`, `dy`) physical pixels without resizing, activating or restacking it.
pub fn move_by(id: WindowId, dx: i32, dy: i32) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::SWP_NOSIZE;
    let hwnd = hwnd_of(id);
    // SAFETY: `r` is a local out-parameter; a stale HWND makes both calls fail harmlessly.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        if GetWindowRect(hwnd, &mut r) == 0 {
            return false;
        }
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            r.left + dx,
            r.top + dy,
            0,
            0,
            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER,
        ) != 0
    }
}

/// [`sys_command`], but waiting (up to half a second) until the window has done it, so its new
/// size can be read straight after.
pub fn sys_command_now(id: WindowId, cmd: SysCommand) -> bool {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SendMessageTimeoutW, SMTO_ABORTIFHUNG, WM_SYSCOMMAND,
    };
    const SC_MINIMIZE: usize = 0xF020;
    const SC_MAXIMIZE: usize = 0xF030;
    const SC_RESTORE: usize = 0xF120;
    const SC_CLOSE: usize = 0xF060;
    let code = match cmd {
        SysCommand::Close => SC_CLOSE,
        SysCommand::Minimize => SC_MINIMIZE,
        SysCommand::Zoom if is_maximized(id) => SC_RESTORE,
        SysCommand::Zoom => SC_MAXIMIZE,
    };
    let mut out = 0usize;
    // SAFETY: a stale or hung HWND makes the call fail or time out harmlessly.
    unsafe {
        SendMessageTimeoutW(
            hwnd_of(id),
            WM_SYSCOMMAND,
            code,
            0,
            SMTO_ABORTIFHUNG,
            500,
            &mut out,
        ) != 0
    }
}

/// The window's full rectangle, invisible resize borders included.
pub fn outer_rect(id: WindowId) -> Option<Rect> {
    // SAFETY: `r` is a local out-parameter.
    unsafe {
        let mut r: RECT = std::mem::zeroed();
        (GetWindowRect(hwnd_of(id), &mut r) != 0).then(|| from_win(r))
    }
}

/// Height of the title bar in physical pixels for this window's monitor.
pub fn caption_height(id: WindowId) -> i32 {
    use windows_sys::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        SM_CXPADDEDBORDER, SM_CYCAPTION, SM_CYSIZEFRAME,
    };
    // SAFETY: plain value calls; a stale HWND gives 0 dpi, handled.
    unsafe {
        let mut dpi = GetDpiForWindow(hwnd_of(id));
        if dpi == 0 {
            dpi = 96;
        }
        GetSystemMetricsForDpi(SM_CYCAPTION, dpi)
            + GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi)
            + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

thread_local! {
    static TRACKED: Cell<isize> = const { Cell::new(0) };
}

/// Posts `WM_APP + LOCATION_CHANGED` to the host whenever the tracked window moves, resizes or
/// changes its title.
/// Every window's move fires the underlying event; the callback drops all but one window with a
/// single integer compare.
pub struct LocationWatch {
    hook: HWINEVENTHOOK,
}

impl LocationWatch {
    pub fn start(host: &impl OwnedWindow) -> Result<Self> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{
            EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_NAMECHANGE,
        };
        LOC_HOST.with(|h| h.set(host.raw_hwnd().0 as isize));
        // SAFETY: the callback reads thread-locals and posts a message; removed on drop.
        let hook = unsafe {
            SetWinEventHook(
                EVENT_OBJECT_LOCATIONCHANGE,
                // The next event: a title change, so the centred title follows (Explorer folders).
                EVENT_OBJECT_NAMECHANGE,
                std::ptr::null_mut(),
                Some(on_location),
                0,
                0,
                WINEVENT_OUTOFCONTEXT,
            )
        };
        if hook.is_null() {
            bail!("SetWinEventHook failed for window locations");
        }
        Ok(Self { hook })
    }

    /// Which window to report on (`None` stops reports).
    pub fn track(&self, id: Option<WindowId>) {
        TRACKED.with(|t| t.set(id.map_or(0, |i| i.0)));
    }
}

impl Drop for LocationWatch {
    fn drop(&mut self) {
        // SAFETY: our own hook, removed once.
        unsafe {
            UnhookWinEvent(self.hook);
        }
    }
}

thread_local! {
    static LOC_HOST: Cell<isize> = const { Cell::new(0) };
}

unsafe extern "system" fn on_location(
    _hook: HWINEVENTHOOK,
    _event: u32,
    hwnd: HWND,
    id_object: i32,
    _id_child: i32,
    _thread: u32,
    _time: u32,
) {
    // OBJID_WINDOW is 0; carets and cursors report other objects.
    if id_object != 0 || hwnd as isize != TRACKED.with(|t| t.get()) {
        return;
    }
    let host = LOC_HOST.with(|h| h.get()) as HWND;
    if !host.is_null() {
        PostMessageW(host, WM_APP + LOCATION_CHANGED, 0, 0);
    }
}

/// Is Windows set to light app colours?
pub fn system_prefers_light() -> bool {
    crate::registry::read_u32(
        crate::registry::Root::CurrentUser,
        r"Software\Microsoft\Windows\CurrentVersion\Themes\Personalize",
        "AppsUseLightTheme",
    )
    .unwrap_or(1)
        != 0
}

/// The executable file name of a window's program, lower-case (`notepad.exe`), for blocklists.
pub fn program_name(id: WindowId) -> Option<String> {
    let pid = {
        let mut pid = 0u32;
        // SAFETY: local out-parameter; a stale HWND leaves it 0.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::GetWindowThreadProcessId(
                hwnd_of(id),
                &mut pid,
            );
        }
        pid
    };
    let path = crate::window_list::executable_of(pid)?;
    path.rsplit(['\\', '/']).next().map(str::to_ascii_lowercase)
}

/// `WM_APP + ALT_TAB` / `+ ALT_SHIFT_TAB`: the user pressed Alt+Tab (see [`AltTabHook`]).
pub const ALT_TAB: u32 = 15;
pub const ALT_SHIFT_TAB: u32 = 17;

thread_local! {
    static TAB_HOST: Cell<isize> = const { Cell::new(0) };
}

/// **Opt-in.** Takes Alt+Tab away from Windows so the Macoz switcher can answer it.
///
/// Windows refuses `RegisterHotKey` for Alt+Tab, so the only way is a low-level keyboard hook,
/// which some anti-cheat software treats as suspicious. It therefore exists only when the user
/// turns `takeover_alt_tab` on; it sees one key (Tab with Alt held), keeps nothing, and the
/// hook is removed on drop. A hook that stalls is dropped by Windows after its timeout.
pub struct AltTabHook {
    hook: windows_sys::Win32::UI::WindowsAndMessaging::HHOOK,
}

impl AltTabHook {
    pub fn start(host: &impl OwnedWindow) -> Result<Self> {
        use windows_sys::Win32::UI::WindowsAndMessaging::{SetWindowsHookExW, WH_KEYBOARD_LL};
        TAB_HOST.with(|h| h.set(host.raw_hwnd().0 as isize));
        // SAFETY: a low-level hook with a callback that only reads its argument and posts a
        // message; removed on drop.
        let hook =
            unsafe { SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), std::ptr::null_mut(), 0) };
        if hook.is_null() {
            bail!("SetWindowsHookExW failed");
        }
        Ok(Self { hook })
    }
}

impl Drop for AltTabHook {
    fn drop(&mut self) {
        // SAFETY: our own hook, removed once.
        unsafe {
            windows_sys::Win32::UI::WindowsAndMessaging::UnhookWindowsHookEx(self.hook);
        }
    }
}

unsafe extern "system" fn on_key(code: i32, wparam: usize, lparam: isize) -> isize {
    use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_SHIFT, VK_TAB};
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        CallNextHookEx, KBDLLHOOKSTRUCT, LLKHF_ALTDOWN, WM_SYSKEYDOWN,
    };
    if code >= 0 && wparam == WM_SYSKEYDOWN as usize {
        let k = &*(lparam as *const KBDLLHOOKSTRUCT);
        if k.vkCode == u32::from(VK_TAB) && k.flags & LLKHF_ALTDOWN != 0 {
            let host = TAB_HOST.with(|h| h.get()) as HWND;
            if !host.is_null() {
                let shift = GetAsyncKeyState(i32::from(VK_SHIFT)) < 0;
                PostMessageW(
                    host,
                    WM_APP + if shift { ALT_SHIFT_TAB } else { ALT_TAB },
                    0,
                    0,
                );
                return 1; // swallow: Windows' own switcher must not also open
            }
        }
    }
    CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam)
}

// ---- macOS window buttons ----------------------------------------------------------------------

const WS_SYSMENU_BIT: isize = windows_sys::Win32::UI::WindowsAndMessaging::WS_SYSMENU as isize;

/// Tell Windows a window's frame changed so it redraws its title bar (after a style change).
fn frame_changed(hwnd: HWND) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE};
    // SAFETY: a stale HWND makes the call fail harmlessly.
    unsafe {
        SetWindowPos(
            hwnd,
            std::ptr::null_mut(),
            0,
            0,
            0,
            0,
            SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
        );
    }
}

/// Switch off the minimize, maximize and close buttons Windows draws in a window's title bar
/// (and its title-bar icon and system menu), by removing `WS_SYSMENU`. The minimize/maximize
/// style bits stay, so double-click-to-zoom, Win+Up/Down and `WM_SYSCOMMAND` keep working.
///
/// Programs running as administrator refuse the change (UI Privilege Isolation) and keep their
/// buttons.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ButtonsOff {
    /// We switched them off; [`restore_native_buttons`] gives them back.
    Changed,
    /// The window never had them: nothing to give back.
    AlreadyOff,
    /// The window refused.
    Refused,
}

pub fn hide_native_buttons(id: WindowId) -> ButtonsOff {
    use windows_sys::Win32::UI::WindowsAndMessaging::SetWindowLongPtrW;
    let hwnd = hwnd_of(id);
    // SAFETY: style reads and writes on a window handle; a stale handle fails harmlessly.
    unsafe {
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if style == 0 {
            return ButtonsOff::Refused;
        }
        if style & WS_SYSMENU_BIT == 0 {
            return ButtonsOff::AlreadyOff;
        }
        SetWindowLongPtrW(hwnd, GWL_STYLE, style & !WS_SYSMENU_BIT);
        let now = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if now & WS_SYSMENU_BIT != 0 {
            return ButtonsOff::Refused;
        }
        frame_changed(hwnd);
        ButtonsOff::Changed
    }
}

/// Give a window back the buttons [`hide_native_buttons`] took away.
pub fn restore_native_buttons(id: WindowId) {
    use windows_sys::Win32::UI::WindowsAndMessaging::{IsWindow, SetWindowLongPtrW};
    let hwnd = hwnd_of(id);
    // SAFETY: as above.
    unsafe {
        if IsWindow(hwnd) == 0 {
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_STYLE);
        if style != 0 && style & WS_SYSMENU_BIT == 0 {
            SetWindowLongPtrW(hwnd, GWL_STYLE, style | WS_SYSMENU_BIT);
            frame_changed(hwnd);
        }
    }
}

/// What [`macoz_core::titlebar::classify`] needs to know about a window, in screen pixels:
/// Windows' title-bar rectangle, where the client area starts, and Windows' caption-button area.
/// All read from outside the program (`GetTitleBarInfo`, `ClientToScreen`, DWM), no messages sent.
pub struct TitleFacts {
    pub title_bar: Option<Rect>,
    pub client_top: i32,
    pub buttons: Option<Rect>,
}

pub fn title_facts(id: WindowId) -> Option<TitleFacts> {
    use windows_sys::Win32::Foundation::POINT;
    use windows_sys::Win32::Graphics::Dwm::DWMWA_CAPTION_BUTTON_BOUNDS;
    use windows_sys::Win32::Graphics::Gdi::ClientToScreen;
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetTitleBarInfo, TITLEBARINFO};
    let hwnd = hwnd_of(id);
    // SAFETY: every out-parameter is a local of the size the call expects; `cbSize` is set.
    unsafe {
        let mut tbi: TITLEBARINFO = std::mem::zeroed();
        tbi.cbSize = std::mem::size_of::<TITLEBARINFO>() as u32;
        let title_bar = (GetTitleBarInfo(hwnd, &mut tbi) != 0)
            .then(|| from_win(tbi.rcTitleBar))
            .filter(|r| r.height() > 0);
        let mut origin = POINT { x: 0, y: 0 };
        if ClientToScreen(hwnd, &mut origin) == 0 {
            return None;
        }
        // Caption-button bounds come window-relative (to the outer window rectangle).
        let mut b: RECT = std::mem::zeroed();
        let mut outer: RECT = std::mem::zeroed();
        let buttons = (DwmGetWindowAttribute(
            hwnd,
            DWMWA_CAPTION_BUTTON_BOUNDS as u32,
            &mut b as *mut RECT as *mut _,
            std::mem::size_of::<RECT>() as u32,
        ) == 0
            && GetWindowRect(hwnd, &mut outer) != 0
            && b.right > b.left)
            .then(|| {
                Rect::new(
                    outer.left + b.left,
                    outer.top + b.top,
                    outer.left + b.right,
                    outer.top + b.bottom,
                )
            });
        Some(TitleFacts {
            title_bar,
            client_top: origin.y,
            buttons,
        })
    }
}

/// A window's title text (empty when it has none).
pub fn title(id: WindowId) -> String {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetWindowTextLengthW, GetWindowTextW};
    let hwnd = hwnd_of(id);
    // SAFETY: `buf` is sized from the reported length plus the terminator.
    unsafe {
        let len = GetWindowTextLengthW(hwnd);
        if len <= 0 {
            return String::new();
        }
        let mut buf = vec![0u16; len as usize + 1];
        let n = GetWindowTextW(hwnd, buf.as_mut_ptr(), buf.len() as i32);
        String::from_utf16_lossy(&buf[..n.max(0) as usize])
    }
}

/// The colour of one screen pixel as `(r, g, b)`, for painting over a program's own buttons in
/// the colour of the title bar around them.
pub fn screen_pixel(x: i32, y: i32) -> Option<(u8, u8, u8)> {
    use windows_sys::Win32::Graphics::Gdi::{GetDC, GetPixel, ReleaseDC, CLR_INVALID};
    // SAFETY: the screen DC is released before returning.
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if dc.is_null() {
            return None;
        }
        let c = GetPixel(dc, x, y);
        ReleaseDC(std::ptr::null_mut(), dc);
        (c != CLR_INVALID).then_some((c as u8, (c >> 8) as u8, (c >> 16) as u8))
    }
}
