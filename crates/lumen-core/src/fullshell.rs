//! The messages a shell receives in place of Explorer, decoded (`plan.md` Phase 9).
//!
//! Programs reach the shell's `Shell_TrayWnd` with `WM_COPYDATA`. Two kinds matter:
//! `dwData == 0` is an appbar request from `SHAppBarMessage`, `dwData == 1` a notification-area
//! icon from `Shell_NotifyIcon`. Neither format is documented; the layouts here are the ones
//! Windows has used since Vista (handles travel as 32-bit values so 32- and 64-bit programs
//! agree), confirmed against real traffic in the test VM. Pure code: bytes in, values out.

use crate::geometry::Rect;

fn u32_at(b: &[u8], at: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn i32_at(b: &[u8], at: usize) -> Option<i32> {
    Some(i32::from_le_bytes(b.get(at..at + 4)?.try_into().ok()?))
}

fn wide_at(b: &[u8], at: usize, chars: usize) -> String {
    let Some(slice) = b.get(at..at + chars * 2) else {
        return String::new();
    };
    let units: Vec<u16> = slice
        .chunks_exact(2)
        .map(|c| u16::from_le_bytes([c[0], c[1]]))
        .take_while(|u| *u != 0)
        .collect();
    String::from_utf16_lossy(&units)
}

// ---- appbars ------------------------------------------------------------------------------------

pub const ABM_NEW: u32 = 0;
pub const ABM_REMOVE: u32 = 1;
pub const ABM_QUERYPOS: u32 = 2;
pub const ABM_SETPOS: u32 = 3;
pub const ABM_GETSTATE: u32 = 4;
pub const ABM_GETTASKBARPOS: u32 = 5;
pub const ABM_ACTIVATE: u32 = 6;
pub const ABM_GETAUTOHIDEBAR: u32 = 7;
pub const ABM_SETAUTOHIDEBAR: u32 = 8;
pub const ABM_WINDOWPOSCHANGED: u32 = 9;
pub const ABM_SETSTATE: u32 = 10;

/// The edge an appbar sits on (`ABE_*`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AbEdge {
    Left,
    Top,
    Right,
    Bottom,
}

impl AbEdge {
    pub fn from_raw(v: u32) -> Option<Self> {
        Some(match v {
            0 => AbEdge::Left,
            1 => AbEdge::Top,
            2 => AbEdge::Right,
            3 => AbEdge::Bottom,
            _ => return None,
        })
    }
}

/// One `SHAppBarMessage` request (`APPBARMSGDATAV3`, layout read from real traffic in the test VM):
/// the program's 40-byte `APPBARDATA` (size, window, callback, edge, rectangle, 64-bit lParam), then
/// the message at 40, a 64-bit shared-memory handle for the answer at 48, and the sender's process
/// id at 56.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AppBarMsg {
    pub message: u32,
    pub hwnd: u32,
    pub callback: u32,
    pub edge: u32,
    pub rect: Rect,
    pub lparam: i32,
    pub shared_memory: u32,
    pub pid: u32,
}

/// Size of `APPBARDATA` as it travels (all 32-bit fields, plus padding).
pub const APPBARDATA_LEN: usize = 40;

impl AppBarMsg {
    pub fn parse(b: &[u8]) -> Option<Self> {
        if b.len() < APPBARDATA_LEN + 20 {
            return None;
        }
        Some(Self {
            hwnd: u32_at(b, 4)?,
            callback: u32_at(b, 8)?,
            edge: u32_at(b, 12)?,
            rect: Rect::new(
                i32_at(b, 16)?,
                i32_at(b, 20)?,
                i32_at(b, 24)?,
                i32_at(b, 28)?,
            ),
            lparam: i32_at(b, 32)?,
            message: u32_at(b, APPBARDATA_LEN)?,
            shared_memory: u32_at(b, APPBARDATA_LEN + 8)?,
            pid: u32_at(b, APPBARDATA_LEN + 16)?,
        })
    }
}

/// Registered appbars and the screen space they hold.
#[derive(Default, Debug)]
pub struct AppBars {
    bars: Vec<(u32, AbEdge, Rect)>,
}

impl AppBars {
    pub fn add(&mut self, hwnd: u32) -> bool {
        if self.bars.iter().any(|(h, _, _)| *h == hwnd) {
            return false;
        }
        self.bars.push((hwnd, AbEdge::Top, Rect::new(0, 0, 0, 0)));
        true
    }

    pub fn remove(&mut self, hwnd: u32) -> bool {
        let before = self.bars.len();
        self.bars.retain(|(h, _, _)| *h != hwnd);
        before != self.bars.len()
    }

    pub fn contains(&self, hwnd: u32) -> bool {
        self.bars.iter().any(|(h, _, _)| *h == hwnd)
    }

    /// Where an appbar may go: its request, pushed off the space other bars on the same monitor
    /// already hold on that edge (the first bar on an edge keeps the outside).
    pub fn query(&self, hwnd: u32, edge: AbEdge, want: Rect) -> Rect {
        let mut r = want;
        for (h, e, held) in &self.bars {
            if *h == hwnd
                || *e != edge
                || held.width() <= 0
                || held.height() <= 0
                || !overlaps(*held, want)
            {
                continue;
            }
            match edge {
                AbEdge::Top => {
                    let shift = held.bottom - r.top;
                    if shift > 0 {
                        r.top += shift;
                        r.bottom += shift;
                    }
                }
                AbEdge::Bottom => {
                    let shift = r.bottom - held.top;
                    if shift > 0 {
                        r.top -= shift;
                        r.bottom -= shift;
                    }
                }
                AbEdge::Left => {
                    let shift = held.right - r.left;
                    if shift > 0 {
                        r.left += shift;
                        r.right += shift;
                    }
                }
                AbEdge::Right => {
                    let shift = r.right - held.left;
                    if shift > 0 {
                        r.left -= shift;
                        r.right -= shift;
                    }
                }
            }
        }
        r
    }

    pub fn set(&mut self, hwnd: u32, edge: AbEdge, rect: Rect) -> bool {
        match self.bars.iter_mut().find(|(h, _, _)| *h == hwnd) {
            Some(b) => {
                let changed = (b.1, b.2) != (edge, rect);
                *b = (hwnd, edge, rect);
                changed
            }
            None => false,
        }
    }

    /// The work area of a monitor: its rectangle minus what the appbars on it hold.
    pub fn work_area(&self, monitor: Rect) -> Rect {
        let mut w = monitor;
        for (_, edge, r) in &self.bars {
            if r.width() <= 0 || r.height() <= 0 || !overlaps(*r, monitor) {
                continue;
            }
            match edge {
                AbEdge::Top => w.top = w.top.max(r.bottom),
                AbEdge::Bottom => w.bottom = w.bottom.min(r.top),
                AbEdge::Left => w.left = w.left.max(r.right),
                AbEdge::Right => w.right = w.right.min(r.left),
            }
        }
        if w.width() <= 0 || w.height() <= 0 {
            return monitor; // nonsense requests must not collapse the screen
        }
        w
    }
}

fn overlaps(a: Rect, b: Rect) -> bool {
    a.left < b.right && b.left < a.right && a.top < b.bottom && b.top < a.bottom
}

// ---- notification-area icons --------------------------------------------------------------------

pub const NIM_ADD: u32 = 0;
pub const NIM_MODIFY: u32 = 1;
pub const NIM_DELETE: u32 = 2;
pub const NIM_SETFOCUS: u32 = 3;
pub const NIM_SETVERSION: u32 = 4;

pub const NIF_MESSAGE: u32 = 0x1;
pub const NIF_ICON: u32 = 0x2;
pub const NIF_TIP: u32 = 0x4;
pub const NIF_STATE: u32 = 0x8;
pub const NIF_GUID: u32 = 0x20;

/// `NIS_HIDDEN`: the program asked for its icon to be hidden.
pub const NIS_HIDDEN: u32 = 0x1;

const TRAY_SIGNATURE: u32 = 0x3475_3423;

/// One `Shell_NotifyIcon` call (`SHELLTRAYDATA`: a signature, the message, then
/// `NOTIFYICONDATA` with 32-bit handles).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NotifyMsg {
    pub message: u32,
    pub hwnd: u32,
    pub id: u32,
    pub flags: u32,
    pub callback: u32,
    pub hicon: u32,
    pub tip: String,
    pub state: u32,
    pub state_mask: u32,
    /// `uVersion` (with `NIM_SETVERSION`) or the balloon timeout.
    pub version: u32,
    pub guid: [u8; 16],
}

impl NotifyMsg {
    pub fn parse(b: &[u8]) -> Option<Self> {
        if u32_at(b, 0)? != TRAY_SIGNATURE {
            return None;
        }
        let n = 8; // NOTIFYICONDATA starts after the signature and the message
        Some(Self {
            message: u32_at(b, 4)?,
            hwnd: u32_at(b, n + 4)?,
            id: u32_at(b, n + 8)?,
            flags: u32_at(b, n + 12)?,
            callback: u32_at(b, n + 16)?,
            hicon: u32_at(b, n + 20)?,
            tip: wide_at(b, n + 24, 128),
            state: u32_at(b, n + 280).unwrap_or(0),
            state_mask: u32_at(b, n + 284).unwrap_or(0),
            version: u32_at(b, n + 800).unwrap_or(0),
            guid: b
                .get(n + 936..n + 952)
                .and_then(|s| s.try_into().ok())
                .unwrap_or([0; 16]),
        })
    }

    /// The icon's identity: its GUID when it has one, else its window and id.
    pub fn key(&self) -> String {
        if self.flags & NIF_GUID != 0 && self.guid != [0; 16] {
            self.guid.iter().map(|b| format!("{b:02x}")).collect()
        } else {
            format!("{:x}:{}", self.hwnd, self.id)
        }
    }
}

/// An icon as the shell keeps it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayEntry {
    pub key: String,
    pub hwnd: u32,
    pub id: u32,
    pub callback: u32,
    pub hicon: u32,
    pub tip: String,
    pub hidden: bool,
    pub version: u32,
}

/// The notification area: what programs added, changed and removed.
#[derive(Default, Debug)]
pub struct Tray {
    pub icons: Vec<TrayEntry>,
}

impl Tray {
    /// Apply one message. Returns whether the call succeeded (what `Shell_NotifyIcon` returns)
    /// and whether what is shown changed.
    pub fn apply(&mut self, m: &NotifyMsg) -> (bool, bool) {
        let key = m.key();
        let at = self.icons.iter().position(|i| i.key == key);
        match m.message {
            NIM_ADD => {
                if at.is_some() {
                    return (false, false); // Explorer refuses a duplicate add too
                }
                let mut e = TrayEntry {
                    key,
                    hwnd: m.hwnd,
                    id: m.id,
                    callback: 0,
                    hicon: 0,
                    tip: String::new(),
                    hidden: false,
                    version: 0,
                };
                merge(&mut e, m);
                self.icons.push(e);
                (true, true)
            }
            NIM_MODIFY => match at {
                Some(i) => {
                    let before = self.icons[i].clone();
                    merge(&mut self.icons[i], m);
                    (true, before != self.icons[i])
                }
                None => (false, false),
            },
            NIM_DELETE => match at {
                Some(i) => {
                    self.icons.remove(i);
                    (true, true)
                }
                None => (false, false),
            },
            NIM_SETVERSION => match at {
                Some(i) => {
                    self.icons[i].version = m.version;
                    (true, false)
                }
                None => (false, false),
            },
            NIM_SETFOCUS => (at.is_some(), false),
            _ => (false, false),
        }
    }

    /// Drop icons whose window no longer exists (`alive` says which do).
    pub fn prune(&mut self, alive: impl Fn(u32) -> bool) -> bool {
        let before = self.icons.len();
        self.icons.retain(|i| alive(i.hwnd));
        before != self.icons.len()
    }
}

fn merge(e: &mut TrayEntry, m: &NotifyMsg) {
    if m.flags & NIF_MESSAGE != 0 {
        e.callback = m.callback;
    }
    if m.flags & NIF_ICON != 0 {
        e.hicon = m.hicon;
    }
    if m.flags & NIF_TIP != 0 {
        e.tip = m.tip.clone();
    }
    if m.flags & NIF_STATE != 0 && m.state_mask & NIS_HIDDEN != 0 {
        e.hidden = m.state & NIS_HIDDEN != 0;
    }
}

/// The `(wParam, lParam)` to send an icon's callback for a mouse message at screen point
/// (`x`, `y`): version 4 icons get the point and their id packed, older ones just the id.
pub fn callback_params(entry: &TrayEntry, mouse_message: u32, x: i32, y: i32) -> (usize, isize) {
    if entry.version >= 4 {
        let w = ((y as u32 & 0xFFFF) << 16 | (x as u32 & 0xFFFF)) as usize;
        let l = ((entry.id & 0xFFFF) << 16 | (mouse_message & 0xFFFF)) as isize;
        (w, l)
    } else {
        (entry.id as usize, mouse_message as isize)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn appbar_bytes(message: u32, hwnd: u32, edge: u32, rc: (i32, i32, i32, i32)) -> Vec<u8> {
        let mut b = vec![0u8; APPBARDATA_LEN + 24];
        b[0..4].copy_from_slice(&(APPBARDATA_LEN as u32).to_le_bytes());
        b[4..8].copy_from_slice(&hwnd.to_le_bytes());
        b[8..12].copy_from_slice(&0x8001u32.to_le_bytes());
        b[12..16].copy_from_slice(&edge.to_le_bytes());
        for (i, v) in [rc.0, rc.1, rc.2, rc.3].iter().enumerate() {
            b[16 + i * 4..20 + i * 4].copy_from_slice(&v.to_le_bytes());
        }
        b[APPBARDATA_LEN..APPBARDATA_LEN + 4].copy_from_slice(&message.to_le_bytes());
        b[APPBARDATA_LEN + 8..APPBARDATA_LEN + 12].copy_from_slice(&0x1234u32.to_le_bytes());
        b[APPBARDATA_LEN + 16..APPBARDATA_LEN + 20].copy_from_slice(&4321u32.to_le_bytes());
        b
    }

    #[test]
    fn a_real_get_state_message_decodes() {
        // From the test VM: the menu bar's ABM_GETSTATE (4), process 0x1b64.
        let hex = "28000000f6000200000000000000000000000000000000000000000000000000000000000000000004000000000000000000000000000000641b000000000000";
        let b: Vec<u8> = (0..hex.len() / 2)
            .map(|i| u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).unwrap())
            .collect();
        let m = AppBarMsg::parse(&b).unwrap();
        assert_eq!((m.message, m.hwnd, m.pid), (ABM_GETSTATE, 0x200f6, 0x1b64));
    }

    #[test]
    fn appbar_messages_decode() {
        let m = AppBarMsg::parse(&appbar_bytes(ABM_SETPOS, 0xABCD, 1, (0, 0, 1024, 26))).unwrap();
        assert_eq!(
            (m.message, m.hwnd, m.edge, m.shared_memory, m.pid),
            (ABM_SETPOS, 0xABCD, 1, 0x1234, 4321)
        );
        assert_eq!(m.rect, Rect::new(0, 0, 1024, 26));
        assert!(AppBarMsg::parse(&[0; 10]).is_none());
    }

    #[test]
    fn work_area_leaves_room_for_the_bar_and_the_dock() {
        let screen = Rect::new(0, 0, 1024, 768);
        let mut bars = AppBars::default();
        assert!(bars.add(1));
        assert!(bars.add(2));
        assert!(!bars.add(1), "already registered");
        bars.set(1, AbEdge::Top, Rect::new(0, 0, 1024, 26));
        bars.set(2, AbEdge::Bottom, Rect::new(0, 688, 1024, 768));
        assert_eq!(bars.work_area(screen), Rect::new(0, 26, 1024, 688));
        assert!(bars.remove(2));
        assert_eq!(bars.work_area(screen), Rect::new(0, 26, 1024, 768));
        // A bar on another monitor does not count here.
        bars.set(1, AbEdge::Top, Rect::new(1024, 0, 2048, 26));
        assert_eq!(bars.work_area(screen), screen);
    }

    #[test]
    fn a_second_bar_on_an_edge_stacks_below_the_first() {
        let mut bars = AppBars::default();
        bars.add(1);
        bars.add(2);
        bars.set(1, AbEdge::Top, Rect::new(0, 0, 1024, 26));
        assert_eq!(
            bars.query(2, AbEdge::Top, Rect::new(0, 0, 1024, 40)),
            Rect::new(0, 26, 1024, 66)
        );
        // Asking for itself again does not push itself.
        assert_eq!(
            bars.query(1, AbEdge::Top, Rect::new(0, 0, 1024, 26)),
            Rect::new(0, 0, 1024, 26)
        );
    }

    #[test]
    fn nonsense_cannot_collapse_the_screen() {
        let mut bars = AppBars::default();
        bars.add(1);
        bars.set(1, AbEdge::Top, Rect::new(0, 0, 1024, 900));
        assert_eq!(
            bars.work_area(Rect::new(0, 0, 1024, 768)),
            Rect::new(0, 0, 1024, 768)
        );
    }

    fn tray_bytes(message: u32, hwnd: u32, id: u32, flags: u32, tip: &str) -> Vec<u8> {
        let mut b = vec![0u8; 8 + 956];
        b[0..4].copy_from_slice(&TRAY_SIGNATURE.to_le_bytes());
        b[4..8].copy_from_slice(&message.to_le_bytes());
        b[8..12].copy_from_slice(&956u32.to_le_bytes());
        b[12..16].copy_from_slice(&hwnd.to_le_bytes());
        b[16..20].copy_from_slice(&id.to_le_bytes());
        b[20..24].copy_from_slice(&flags.to_le_bytes());
        b[24..28].copy_from_slice(&0x8123u32.to_le_bytes());
        b[28..32].copy_from_slice(&0x555u32.to_le_bytes());
        for (i, u) in tip.encode_utf16().enumerate() {
            b[32 + i * 2..34 + i * 2].copy_from_slice(&u.to_le_bytes());
        }
        b
    }

    #[test]
    fn tray_messages_decode_and_apply() {
        let add = NotifyMsg::parse(&tray_bytes(
            NIM_ADD,
            0x10,
            7,
            NIF_MESSAGE | NIF_ICON | NIF_TIP,
            "OneDrive",
        ))
        .unwrap();
        assert_eq!(
            (add.hwnd, add.id, add.callback, add.hicon, add.tip.as_str()),
            (0x10, 7, 0x8123, 0x555, "OneDrive")
        );
        let mut t = Tray::default();
        assert_eq!(t.apply(&add), (true, true));
        assert_eq!(t.apply(&add), (false, false), "duplicate add refused");
        let modify = NotifyMsg::parse(&tray_bytes(
            NIM_MODIFY,
            0x10,
            7,
            NIF_TIP,
            "OneDrive - syncing",
        ))
        .unwrap();
        assert_eq!(t.apply(&modify), (true, true));
        assert_eq!(t.icons[0].tip, "OneDrive - syncing");
        assert_eq!(
            t.icons[0].hicon, 0x555,
            "an update without NIF_ICON keeps the icon"
        );
        let del = NotifyMsg::parse(&tray_bytes(NIM_DELETE, 0x10, 7, 0, "")).unwrap();
        assert_eq!(t.apply(&del), (true, true));
        assert!(t.icons.is_empty());
        assert!(NotifyMsg::parse(&[0u8; 20]).is_none(), "wrong signature");
    }

    #[test]
    fn dead_windows_lose_their_icons() {
        let mut t = Tray::default();
        t.apply(&NotifyMsg::parse(&tray_bytes(NIM_ADD, 1, 1, NIF_ICON, "")).unwrap());
        t.apply(&NotifyMsg::parse(&tray_bytes(NIM_ADD, 2, 1, NIF_ICON, "")).unwrap());
        assert!(t.prune(|h| h == 2));
        assert_eq!(t.icons.len(), 1);
    }

    #[test]
    fn callbacks_follow_the_icon_version() {
        let mut e = TrayEntry {
            key: "k".into(),
            hwnd: 1,
            id: 7,
            callback: 0x8001,
            hicon: 0,
            tip: String::new(),
            hidden: false,
            version: 0,
        };
        assert_eq!(callback_params(&e, 0x0202, 100, 5), (7, 0x0202));
        e.version = 4;
        let (w, l) = callback_params(&e, 0x0202, 100, 5);
        assert_eq!(w, (5 << 16) | 100);
        assert_eq!(l, ((7 << 16) | 0x0202) as isize);
    }
}
