//! `lumen-missioncontrol` — the window manager process (`plan.md` Phase 5).
//!
//! Snapping with hotkeys and by dragging to a screen edge (with a ghost preview), and, in
//! later slices, the Cmd-Tab switcher, Spaces and Mission Control. One hidden host window
//! owns the hotkeys and receives "a window started/stopped being dragged" from a WinEvent;
//! nothing here injects into other programs or installs a low-level input hook.

#![forbid(unsafe_code)]

mod ghost;

use std::collections::HashMap;

use anyhow::Result;
use lumen_core::config::{Config, Windows};
use lumen_core::geometry::Rect;
use lumen_core::ipc::WINDOWS_WINDOW_CLASS;
use lumen_core::logging;
use lumen_core::snap::{self, Binding, Command, Direction, Layout};
use lumen_core::window::WindowId;
use lumen_winapi::layered::{self, LayeredWindow, SurfaceEvent};
use lumen_winapi::monitor::{self, Monitor};
use lumen_winapi::{dpi, pointer, tray, wm};
use tracing::{debug, info, warn};

const DRAG_TIMER: usize = 2;
const DRAG_TICK_MS: u32 = 16;
/// Corner squares of the drag zones, in logical pixels.
const CORNER: i32 = 80;

/// What we remember about a window we moved.
#[derive(Clone, Copy)]
struct Placed {
    layout: Layout,
    /// Where it was before our first snap, for Restore and for un-snapping.
    original: Rect,
}

struct Manager {
    host: LayeredWindow,
    ghost: ghost::Ghost,
    cfg: Windows,
    bindings: Vec<Binding>,
    placed: HashMap<WindowId, Placed>,
    drag: Option<Drag>,
}

/// A window the user is dragging right now.
struct Drag {
    id: WindowId,
    start: Rect,
    zone: Option<Layout>,
}

fn monitor_at(x: i32, y: i32) -> Option<Monitor> {
    let all = monitor::all();
    all.iter()
        .find(|m| x >= m.rect.left && x < m.rect.right && y >= m.rect.top && y < m.rect.bottom)
        .or_else(|| all.iter().find(|m| m.primary))
        .copied()
}

fn monitor_of(rect: Rect) -> Option<Monitor> {
    monitor_at((rect.left + rect.right) / 2, (rect.top + rect.bottom) / 2)
}

fn near(a: Rect, b: Rect) -> bool {
    let d = 6;
    (a.left - b.left).abs() <= d
        && (a.top - b.top).abs() <= d
        && (a.right - b.right).abs() <= d
        && (a.bottom - b.bottom).abs() <= d
}

impl Manager {
    fn gap(&self, m: &Monitor) -> i32 {
        (self.cfg.gap as f32 * m.scale()).round() as i32
    }

    fn register_hotkeys(&self) {
        for (i, b) in self.bindings.iter().enumerate() {
            let Some((mods, vk)) = lumen_core::keys::parse_hotkey(&b.key) else {
                warn!(key = %b.key, "not a valid hotkey");
                continue;
            };
            if let Err(err) = self.host.register_hotkey(i as i32 + 1, mods, vk) {
                warn!(error = %err, key = %b.key, "snap hotkey is taken by another program");
            }
        }
    }

    fn on_hotkey(&mut self, id: i32) {
        let Some(binding) = self.bindings.get((id - 1) as usize) else {
            return;
        };
        let command = binding.command;
        let Some(window) = wm::foreground_snappable() else {
            debug!("no snappable window in front");
            return;
        };
        let Some(now) = wm::visible_rect(window) else {
            return;
        };
        let Some(mon) = monitor_of(now) else { return };
        let gap = self.gap(&mon);
        // The layout the window is *still* in: a manual move since the last snap forgets it.
        let current = self
            .placed
            .get(&window)
            .copied()
            .filter(|p| near(p.layout.rect(mon.work, gap), now));
        let original = self.placed.get(&window).map_or(now, |p| p.original);
        match command {
            Command::Snap(dir) => {
                let layout = snap::combine(current.map(|p| p.layout), dir)
                    .unwrap_or_else(|| snap::next_in_cycle(dir, current.map(|p| p.layout)));
                self.apply(window, layout, mon, original);
            }
            Command::Layout(layout) => {
                let layout = if current.map(|p| p.layout) == Some(layout) && layout.is_maximize() {
                    // Pressing maximize again gives the old size back.
                    return self.restore(window);
                } else {
                    layout
                };
                self.apply(window, layout, mon, original);
            }
            Command::Restore => self.restore(window),
            Command::NextMonitor => {
                let all = monitor::all();
                if all.len() < 2 {
                    return;
                }
                let at = all.iter().position(|m| m.rect == mon.rect).unwrap_or(0);
                let next = all[(at + 1) % all.len()];
                match current {
                    Some(p) => self.apply(window, p.layout, next, original),
                    None => {
                        let target = snap::transfer(now, mon.work, next.work);
                        wm::place(window, target);
                    }
                }
            }
        }
    }

    fn apply(&mut self, window: WindowId, layout: Layout, mon: Monitor, original: Rect) {
        let rect = layout.rect(mon.work, self.gap(&mon));
        if wm::place(window, rect) {
            info!(?layout, ?rect, "snapped");
            self.placed.insert(window, Placed { layout, original });
        } else {
            warn!(
                ?layout,
                "could not move the window (is it running as administrator?)"
            );
        }
    }

    fn restore(&mut self, window: WindowId) {
        if let Some(p) = self.placed.remove(&window) {
            wm::place(window, p.original);
            info!(rect = ?p.original, "restored");
        }
    }

    // ---- drag to edge --------------------------------------------------------------------

    fn drag_started(&mut self) {
        if !self.cfg.drag_to_snap {
            return;
        }
        let Some(id) = wm::dragged() else {
            debug!("drag started but no window recorded");
            return;
        };
        if !wm::snappable(id) {
            debug!(?id, "dragged window is not snappable");
            return;
        }
        let Some(start) = wm::visible_rect(id) else {
            return;
        };
        debug!(?id, ?start, "drag started");
        self.drag = Some(Drag {
            id,
            start,
            zone: None,
        });
        self.host.set_timer(DRAG_TIMER, DRAG_TICK_MS);
    }

    fn drag_tick(&mut self) {
        let Some(drag) = self.drag.as_mut() else {
            self.host.kill_timer(DRAG_TIMER);
            return;
        };
        let Some((x, y)) = pointer::cursor() else {
            return;
        };
        let Some(mon) = monitor_at(x, y) else { return };
        let s = mon.scale();
        let edge = (self.cfg.edge as f32 * s) as i32;
        let corner = (CORNER as f32 * s) as i32;
        let zone = snap::zone_at(x, y, mon.rect, edge, corner);
        if zone == drag.zone {
            return;
        }
        drag.zone = zone;
        debug!(?zone, x, y, "drag zone");
        let gap = (self.cfg.gap as f32 * s).round() as i32;
        match zone {
            Some(layout) => self.ghost.show(layout.rect(mon.work, gap), s),
            None => self.ghost.hide(),
        }
    }

    fn drag_ended(&mut self) {
        self.host.kill_timer(DRAG_TIMER);
        self.ghost.hide();
        let Some(drag) = self.drag.take() else {
            return;
        };
        wm::forget_dragged();
        let Some(layout) = drag.zone else { return };
        // A resize drag that ended at an edge is a resize, not a snap.
        let Some(now) = wm::visible_rect(drag.id) else {
            return;
        };
        if now.width() != drag.start.width() || now.height() != drag.start.height() {
            return;
        }
        let Some((x, y)) = pointer::cursor() else {
            return;
        };
        let Some(mon) = monitor_at(x, y) else { return };
        let original = self.placed.get(&drag.id).map_or(drag.start, |p| p.original);
        self.apply(drag.id, layout, mon, original);
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("windows")?;
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in lumen-missioncontrol");
        default_hook(info);
    }));
    let config = Config::load_or_create()?;
    let host = LayeredWindow::create(WINDOWS_WINDOW_CLASS, "Lumen Windows")?;
    host.set_visible(false);
    let bindings = if config.windows.snap_hotkeys {
        snap::default_bindings()
    } else {
        Vec::new()
    };
    let _watch = if config.windows.drag_to_snap {
        match wm::MoveWatch::start(&host) {
            Ok(w) => Some((w, wm::NativeSnap::suspend())),
            Err(err) => {
                warn!(error = %err, "drag-to-snap is unavailable");
                None
            }
        }
    } else {
        None
    };
    let mut mgr = Manager {
        host,
        ghost: ghost::Ghost::new()?,
        cfg: config.windows.clone(),
        bindings,
        placed: HashMap::new(),
        drag: None,
    };
    mgr.register_hotkeys();
    info!(hotkeys = mgr.bindings.len(), "window manager ready");

    while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Hotkey(id) => mgr.on_hotkey(id),
                SurfaceEvent::AppMessage(wm::MOVE_START) => mgr.drag_started(),
                SurfaceEvent::AppMessage(wm::MOVE_END) => mgr.drag_ended(),
                SurfaceEvent::Timer(DRAG_TIMER) => mgr.drag_tick(),
                SurfaceEvent::CloseRequested => return Ok(()),
                _ => {}
            }
        }
    }
    Ok(())
}

// Keep `Direction` referenced for readers grepping the command table.
#[allow(dead_code)]
const _ARROWS: [Direction; 4] = [
    Direction::Left,
    Direction::Right,
    Direction::Up,
    Direction::Down,
];
