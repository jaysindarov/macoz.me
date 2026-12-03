//! Full Shell Mode: being the taskbar for other programs (`plan.md` Phase 9).
//!
//! With Explorer gone, `Shell_TrayWnd` is ours (`lumen_winapi::trayhost`). Appbar requests get
//! screen space and the work area follows; notification icons are kept here, drawn into PNGs and
//! handed to the menu bar through `%APPDATA%\Lumen\tray.json`, and clicks come back from the bar
//! and are delivered to each icon's program the way the taskbar would.

use std::cell::RefCell;
use std::rc::Rc;

use lumen_core::fullshell::{self, AbEdge, AppBarMsg, AppBars, NotifyMsg, Tray};
use lumen_core::geometry::Rect;
use lumen_winapi::trayhost::{self, CopyData, TrayHost};
use lumen_winapi::{capture, layered, monitor, pointer};
use tracing::{debug, info, warn};

/// Posted to the menu bar when the notification icons change (`WM_APP + 18`).
pub const TRAY_CHANGED: u32 = 18;

#[derive(Default)]
pub struct State {
    bars: AppBars,
    tray: Tray,
    /// Work areas last set, per monitor rectangle.
    work: Vec<(Rect, Rect)>,
}

pub type Shared = Rc<RefCell<State>>;

fn tray_file() -> Option<std::path::PathBuf> {
    Some(lumen_core::paths::data_dir().ok()?.join("tray.json"))
}

/// Remove a `tray.json` left from an earlier Full Shell session.
pub fn clear_tray_file() {
    if let Some(p) = tray_file() {
        let _ = std::fs::remove_file(p);
    }
}

pub fn start() -> Option<(TrayHost, Shared)> {
    clear_tray_file();
    let state: Shared = Rc::new(RefCell::new(State::default()));
    let s = state.clone();
    let host = TrayHost::create(Box::new(move |data: &CopyData| handle(&s, data)));
    match host {
        Ok(h) => {
            info!("Full Shell Mode: taskbar window created");
            Some((h, state))
        }
        Err(err) => {
            warn!(error = %err, "Full Shell Mode: no taskbar window");
            None
        }
    }
}

fn handle(state: &Shared, data: &CopyData) -> isize {
    // The first messages are logged whole, so the layouts can be checked against real traffic.
    thread_local! { static SEEN: std::cell::Cell<u32> = const { std::cell::Cell::new(0) }; }
    let n = SEEN.with(|s| {
        s.set(s.get() + 1);
        s.get()
    });
    if n <= 40 {
        let hex: String = data
            .bytes
            .iter()
            .take(240)
            .map(|b| format!("{b:02x}"))
            .collect();
        info!(n, kind = data.kind, len = data.bytes.len(), %hex, "taskbar message");
    }
    match data.kind {
        0 => match AppBarMsg::parse(&data.bytes) {
            Some(m) => appbar(state, &m),
            None => {
                debug!(len = data.bytes.len(), "unreadable appbar message");
                0
            }
        },
        1 => match NotifyMsg::parse(&data.bytes) {
            Some(m) => notify(state, &m),
            None => {
                debug!(
                    len = data.bytes.len(),
                    "unreadable notification-icon message"
                );
                0
            }
        },
        other => {
            debug!(
                kind = other,
                len = data.bytes.len(),
                "taskbar message of a kind we do not handle"
            );
            0
        }
    }
}

fn appbar(state: &Shared, m: &AppBarMsg) -> isize {
    let mut st = state.borrow_mut();
    let edge = AbEdge::from_raw(m.edge).unwrap_or(AbEdge::Top);
    debug!(message = m.message, hwnd = m.hwnd, ?edge, rect = ?m.rect, "appbar");
    match m.message {
        fullshell::ABM_NEW => isize::from(st.bars.add(m.hwnd)),
        fullshell::ABM_REMOVE => {
            st.bars.remove(m.hwnd);
            update_work_areas(&mut st);
            1
        }
        fullshell::ABM_QUERYPOS => {
            let r = st.bars.query(m.hwnd, edge, m.rect);
            trayhost::write_appbar_rect(m.shared_memory, m.pid, r);
            1
        }
        fullshell::ABM_SETPOS => {
            let r = st.bars.query(m.hwnd, edge, m.rect);
            st.bars.set(m.hwnd, edge, r);
            trayhost::write_appbar_rect(m.shared_memory, m.pid, r);
            update_work_areas(&mut st);
            1
        }
        // "Always on top", never auto-hide: there is no Windows taskbar to hide.
        fullshell::ABM_GETSTATE => 2,
        fullshell::ABM_GETTASKBARPOS
        | fullshell::ABM_GETAUTOHIDEBAR
        | fullshell::ABM_SETAUTOHIDEBAR => 0,
        _ => 1,
    }
}

fn update_work_areas(st: &mut State) {
    for m in monitor::all() {
        let work = st.bars.work_area(m.rect);
        let known = st.work.iter().find(|(r, _)| *r == m.rect).map(|(_, w)| *w);
        if known != Some(work) {
            let ok = trayhost::set_work_area(work);
            info!(monitor = ?m.rect, ?work, ok, "work area set");
            st.work.retain(|(r, _)| *r != m.rect);
            st.work.push((m.rect, work));
        }
    }
}

fn notify(state: &Shared, m: &NotifyMsg) -> isize {
    let (ok, changed) = state.borrow_mut().tray.apply(m);
    debug!(message = m.message, key = %m.key(), tip = %m.tip, ok, changed, "notification icon");
    if changed {
        export(&state.borrow().tray);
    }
    isize::from(ok)
}

/// Write the visible icons for the menu bar and tell it.
fn export(tray: &Tray) {
    let icons: Vec<serde_json::Value> = tray
        .icons
        .iter()
        .filter(|i| !i.hidden)
        .filter_map(|i| {
            let pic = capture::icon(i.hicon, 32)?;
            let png = lumen_core::look::encode_png(&pic.rgba, pic.width, pic.height);
            Some(serde_json::json!({ "key": i.key, "tip": i.tip, "png": lumen_core::sdk::base64_encode(&png) }))
        })
        .collect();
    if let Some(p) = tray_file() {
        let text = serde_json::json!({ "icons": icons }).to_string();
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
    }
    layered::post_to_surface(lumen_core::ipc::MENUBAR_WINDOW_CLASS, TRAY_CHANGED);
}

/// The menu bar says icon `index` (in the order of `tray.json`) was clicked.
pub fn click(state: &Shared, index: usize, button: u32) {
    let st = state.borrow();
    let Some(entry) = st
        .tray
        .icons
        .iter()
        .filter(|i| !i.hidden && i.hicon != 0)
        .nth(index)
    else {
        return;
    };
    let (x, y) = pointer::cursor().unwrap_or((0, 0));
    const WM_LBUTTONDOWN: u32 = 0x0201;
    const WM_LBUTTONUP: u32 = 0x0202;
    const WM_RBUTTONDOWN: u32 = 0x0204;
    const WM_RBUTTONUP: u32 = 0x0205;
    const WM_CONTEXTMENU: u32 = 0x007B;
    const NIN_SELECT: u32 = 0x0400;
    let sequence: &[u32] = match (button, entry.version >= 4) {
        (1, true) => &[WM_RBUTTONDOWN, WM_RBUTTONUP, WM_CONTEXTMENU],
        (1, false) => &[WM_RBUTTONDOWN, WM_RBUTTONUP],
        (_, true) => &[WM_LBUTTONDOWN, WM_LBUTTONUP, NIN_SELECT],
        (_, false) => &[WM_LBUTTONDOWN, WM_LBUTTONUP],
    };
    info!(tip = %entry.tip, button, "clicking a notification icon");
    for msg in sequence {
        let (w, l) = fullshell::callback_params(entry, *msg, x, y);
        trayhost::send_tray_callback(entry.hwnd, entry.callback, w, l);
    }
}

/// Forget icons whose program has gone (called on the shell's slow tick).
pub fn prune(state: &Shared) {
    let changed = state.borrow_mut().tray.prune(trayhost::window_alive);
    if changed {
        export(&state.borrow().tray);
    }
}
