//! `macoz-missioncontrol` — the window manager process (`plan.md` Phase 5).
//!
//! Snapping with hotkeys and by dragging to a screen edge (with a ghost preview), and, in
//! later slices, the Cmd-Tab switcher, Spaces and Mission Control. One hidden host window
//! owns the hotkeys and receives "a window started/stopped being dragged" from a WinEvent;
//! nothing here injects into other programs or installs a low-level input hook.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod auto;
mod chrome;
mod gfx;
mod ghost;
mod mission_ui;
mod switcher;
mod windows_state;

use std::collections::HashMap;

use anyhow::Result;
use macoz_core::config::{Config, CornerAction, Windows};
use macoz_core::geometry::Rect;
use macoz_core::gesture::{self, Dwell, Gesture, Recognizer};
use macoz_core::ipc::WINDOWS_WINDOW_CLASS;
use macoz_core::logging;
use macoz_core::snap::{self, Binding, Command, Direction, Layout};
use macoz_core::window::WindowId;
use macoz_winapi::apps::ComApartment;
use macoz_winapi::layered::{self, LayeredWindow, SurfaceEvent};
use macoz_winapi::monitor::{self, Monitor};
use macoz_winapi::{desktops, dpi, pointer, touchpad, tray, window_list, wm};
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
    state: windows_state::State,
    switcher: Option<switcher::Switcher>,
    switcher_mods: u32,
    mission: mission_ui::Mission,
    lights: chrome::Lights,
    bars: chrome::TitleBars,
    location: Option<wm::LocationWatch>,
    recog: Recognizer,
    dwell: Dwell,
    started: std::time::Instant,
    automations: auto::Runner,
}

const SWITCH_BACK_ID: i32 = 41;
const SWITCH_FWD_ID: i32 = 40;
const MISSION_ID: i32 = 42;
const EXPOSE_ID: i32 = 43;
const LIGHTS_ID: i32 = 44;
const WIN_TAB_ID: i32 = 45;
const SWITCH_TIMER: usize = 4;
const CORNER_TIMER: usize = 3;
const LIGHTS_TIMER: usize = 9;
const SHELL_CREATED: u32 = 1;
const SHELL_DESTROYED: u32 = 2;
const SHELL_ACTIVATED: [u32; 2] = [4, 0x8004];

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
            let Some((mods, vk)) = macoz_core::keys::parse_hotkey(&b.key) else {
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

    // ---- switcher, Mission Control, corners, gestures, chrome ---------------------------

    fn cursor_monitor(&self) -> Option<Monitor> {
        let (x, y) = pointer::cursor()?;
        monitor_at(x, y)
    }

    fn register_extra_hotkeys(&mut self) {
        use macoz_core::keys::{parse_hotkey, MOD_SHIFT};
        let host = &self.host;
        if self.cfg.switcher {
            match parse_hotkey(&self.cfg.switcher_hotkey) {
                Some((mods, vk)) => {
                    self.switcher_mods = mods;
                    if let Err(err) = host.register_hotkey(SWITCH_FWD_ID, mods, vk) {
                        warn!(error = %err, key = %self.cfg.switcher_hotkey, "the switcher hotkey is taken (Windows keeps Alt+Tab for itself)");
                    }
                    let _ = host.register_hotkey(SWITCH_BACK_ID, mods | MOD_SHIFT, vk);
                }
                None => warn!(key = %self.cfg.switcher_hotkey, "not a valid hotkey"),
            }
        }
        for (id, key) in [
            (MISSION_ID, &self.cfg.mission_hotkey),
            (EXPOSE_ID, &self.cfg.expose_hotkey),
        ] {
            if key.is_empty() {
                continue;
            }
            match parse_hotkey(key) {
                Some((mods, vk)) => {
                    if let Err(err) = host.register_hotkey(id, mods, vk) {
                        warn!(error = %err, key = %key, "hotkey is taken by another program");
                    }
                }
                None => warn!(key = %key, "not a valid hotkey"),
            }
        }
        // Win+Tab belongs to Explorer's Task View; with Explorer gone it opens Mission Control.
        if let Some((mods, vk)) = parse_hotkey("win+tab") {
            if host.register_hotkey(WIN_TAB_ID, mods, vk).is_ok() {
                info!("Win+Tab opens Mission Control (no Explorer)");
            }
        }
        if self.cfg.traffic_lights {
            // The kill switch: Ctrl+Alt+Shift+T turns the buttons off for this session.
            if let Some((mods, vk)) = parse_hotkey("ctrl+alt+shift+t") {
                let _ = host.register_hotkey(LIGHTS_ID, mods, vk);
            }
        }
    }

    fn open_switcher(&mut self, backwards: bool) {
        let Some(mon) = self.cursor_monitor().or_else(|| monitor::primary().ok()) else {
            return;
        };
        let mods = self.switcher_mods;
        debug!(
            backwards,
            open = self.switcher.as_ref().is_some_and(|s| s.is_open()),
            "switcher key"
        );
        if self.mission.is_open() {
            return;
        }
        if let Some(sw) = self.switcher.as_mut() {
            let was_open = sw.is_open();
            sw.press(mods, backwards, &mut self.state, mon);
            if sw.is_open() && !was_open {
                self.host.set_timer(SWITCH_TIMER, 30);
            }
        }
    }

    fn switcher_tick(&mut self) {
        let Some(mon) = self.cursor_monitor().or_else(|| monitor::primary().ok()) else {
            return;
        };
        let Some(sw) = self.switcher.as_mut() else {
            return;
        };
        match sw.tick(&mut self.state, mon) {
            Some(chosen) => {
                self.host.kill_timer(SWITCH_TIMER);
                if let Some(e) = chosen {
                    switcher::activate(&e);
                }
            }
            None if !sw.is_open() => self.host.kill_timer(SWITCH_TIMER),
            None => {}
        }
    }

    fn open_mission(&mut self, expose: bool) {
        info!(expose, "opening Mission Control");
        let Some(mon) = self.cursor_monitor().or_else(|| monitor::primary().ok()) else {
            return;
        };
        if self.switcher.as_ref().is_some_and(|s| s.is_open()) {
            return;
        }
        self.lights.hide();
        self.mission.open(expose, &mut self.state, mon);
    }

    fn run(&mut self, action: CornerAction) {
        use macoz_core::ipc::{SPOTLIGHT_OPEN_APPS, SPOTLIGHT_OPEN_SEARCH, SPOTLIGHT_WINDOW_CLASS};
        match action {
            CornerAction::None => {}
            CornerAction::MissionControl => self.open_mission(false),
            CornerAction::Expose => self.open_mission(true),
            CornerAction::Launchpad => {
                layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, SPOTLIGHT_OPEN_APPS);
            }
            CornerAction::Search => {
                layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, SPOTLIGHT_OPEN_SEARCH);
            }
        }
    }

    fn corner_tick(&mut self) {
        let Some((x, y)) = pointer::cursor() else {
            return;
        };
        let Some(mon) = monitor_at(x, y) else { return };
        let size = (3.0 * mon.scale()) as i32;
        let at = gesture::corner_at(x, y, mon.rect, size.max(2));
        let now = self.started.elapsed().as_millis() as u64;
        if let Some(corner) = self
            .dwell
            .feed(at, now, u64::from(self.cfg.corner_dwell_ms))
        {
            let action = match corner {
                gesture::Corner::TopLeft => self.cfg.corner_top_left,
                gesture::Corner::TopRight => self.cfg.corner_top_right,
                gesture::Corner::BottomLeft => self.cfg.corner_bottom_left,
                gesture::Corner::BottomRight => self.cfg.corner_bottom_right,
            };
            info!(?corner, ?action, "hot corner");
            self.run(action);
        }
    }

    fn touchpad(&mut self) {
        for frame in touchpad::take_frames() {
            if let Some(g) = self.recog.feed(&frame) {
                info!(?g, "touchpad gesture");
                match g {
                    Gesture::ThreeUp => self.open_mission(false),
                    Gesture::ThreeDown => self.open_mission(true),
                    Gesture::ThreeLeft | Gesture::ThreeRight => {
                        if desktops::support() == macoz_core::spaces::Support::None {
                            continue;
                        }
                        let cur = desktops::current_index();
                        let n = desktops::count();
                        let target = if g == Gesture::ThreeLeft {
                            cur.saturating_sub(1)
                        } else {
                            (cur + 1).min(n - 1)
                        };
                        desktops::switch_to(target);
                    }
                    Gesture::FourPinch => self.run(CornerAction::Launchpad),
                    Gesture::FourSpread => {}
                }
            }
        }
    }

    fn shell_event(&mut self, code: u32, handle: isize) {
        let id = WindowId(handle);
        if code == SHELL_CREATED {
            if let Some(program) = wm::program_name(id) {
                self.automation_opened(&program);
            }
        }
        if SHELL_ACTIVATED.contains(&code) {
            self.state.recent.touch(id);
            if self.cfg.recolor_titlebars {
                self.bars.apply(id, &self.cfg.blocklist);
            }
            self.refresh_lights();
        } else if code == SHELL_CREATED {
            if self.cfg.recolor_titlebars {
                self.bars.apply(id, &self.cfg.blocklist);
            }
        } else if code == SHELL_DESTROYED {
            self.state.recent.forget(id);
            self.state.pictures.remove(&id);
            self.lights.forget(id);
        }
    }

    fn refresh_lights(&mut self) {
        if !self.cfg.traffic_lights {
            return;
        }
        let fg = wm::foreground_snappable()
            .filter(|id| !wm::program_name(*id).is_some_and(|p| self.cfg.blocklist.contains(&p)));
        debug!(?fg, "refresh window buttons");
        if let Some(w) = &self.location {
            w.track(fg);
        }
        let scale = fg
            .and_then(wm::visible_rect)
            .and_then(monitor_of)
            .map_or(1.0, |m| m.scale());
        self.lights.show_on(fg, scale);
        // A new window's colours settle as it finishes opening: look again shortly.
        if self.lights.wants_refresh() {
            self.host.set_timer(LIGHTS_TIMER, 400);
        }
    }

    // ---- automations ------------------------------------------------------------------------

    fn automations_start(&mut self) {
        self.automations.reload(&self.host);
        // Once a minute: re-read the file if it changed, and run what is due.
        self.host.set_timer(auto::CHECK_TIMER, 60_000);
    }

    fn automation_check(&mut self) {
        self.automations.reload(&self.host);
        let due = self.automations.due_now();
        for rule in due {
            self.automations.start(rule);
        }
        self.automation_arm();
    }

    fn run_automation_hotkey(&mut self, id: i32) {
        if let Some(rule) = self.automations.by_hotkey(id) {
            self.automations.start(rule);
            self.automation_arm();
        }
    }

    fn automation_opened(&mut self, program: &str) {
        for rule in self.automations.opened(program) {
            self.automations.start(rule);
        }
        self.automation_arm();
    }

    /// Run steps (and keep a short timer going while there are waits to honour).
    fn automation_arm(&mut self) {
        if self.automations.busy() {
            self.host.set_timer(auto::STEP_TIMER, 100);
            self.automation_step();
        }
    }

    fn automation_step(&mut self) {
        while let Some(action) = self.automations.next_action() {
            use macoz_core::automation::{Action, Show};
            use macoz_core::ipc::{
                SPOTLIGHT_OPEN_APPS, SPOTLIGHT_OPEN_SEARCH, SPOTLIGHT_WINDOW_CLASS,
            };
            info!(?action, "automation step");
            match action {
                Action::Open(target) => macoz_winapi::apps::shell_open_detached(target),
                Action::Snap(layout) => self.snap_front(layout),
                Action::Appearance { dark } => {
                    if let Ok(mut c) = Config::load_or_create() {
                        c.general.appearance = if dark {
                            macoz_core::config::Appearance::Dark
                        } else {
                            macoz_core::config::Appearance::Light
                        };
                        if c.save().is_ok() {
                            // Apply to Windows now (it only does anything if "Apply to Windows" is on).
                            macoz_core::paths::spawn_sibling("macoz-settings.exe", &["--sync"]);
                        }
                    }
                }
                Action::Show(Show::MissionControl) => self.open_mission(false),
                Action::Show(Show::Expose) => self.open_mission(true),
                Action::Show(Show::Launchpad) => {
                    layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, SPOTLIGHT_OPEN_APPS);
                }
                Action::Show(Show::Search) => {
                    layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, SPOTLIGHT_OPEN_SEARCH);
                }
                Action::Wait(ms) => self.automations.wait(ms),
            }
        }
        if !self.automations.busy() {
            self.host.kill_timer(auto::STEP_TIMER);
        }
    }

    /// Snap the window in front into `layout` (the same as the Layout hotkeys).
    fn snap_front(&mut self, layout: Layout) {
        let Some(window) = wm::foreground_snappable() else {
            return;
        };
        let Some(now) = wm::visible_rect(window) else {
            return;
        };
        let Some(mon) = monitor_of(now) else { return };
        let original = self.placed.get(&window).map_or(now, |p| p.original);
        self.apply(window, layout, mon, original);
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
        tracing::error!(panic = %info, "PANIC in macoz-missioncontrol");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;
    let config = Config::load_or_create()?;
    let host = LayeredWindow::create(WINDOWS_WINDOW_CLASS, "Macoz Windows")?;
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
    let location = if config.windows.traffic_lights {
        wm::LocationWatch::start(&host).ok()
    } else {
        None
    };
    // Window activations feed the switcher's order and the title-bar and button features.
    match window_list::subscribe_to_shell_events(&host) {
        Ok(msg) => layered::watch_shell_hook(msg),
        Err(err) => warn!(error = %err, "no window events; the switcher order will not follow use"),
    }
    // In Full Shell Mode there is no Explorer to provide Alt+Tab, so the switcher takes it.
    let full_shell = macoz_winapi::shellreg::full_shell_running();
    let _tab_hook = if config.windows.switcher && (config.windows.takeover_alt_tab || full_shell) {
        match wm::AltTabHook::start(&host) {
            Ok(h) => {
                info!("Alt+Tab taken over by the Macoz switcher");
                Some(h)
            }
            Err(err) => {
                warn!(error = %err, "could not take over Alt+Tab");
                None
            }
        }
    } else {
        None
    };
    let w = &config.windows;
    let mut mgr = Manager {
        host,
        ghost: ghost::Ghost::new()?,
        cfg: config.windows.clone(),
        bindings,
        placed: HashMap::new(),
        drag: None,
        state: windows_state::State {
            blocklist: w.blocklist.clone(),
            ..Default::default()
        },
        switcher: if w.switcher {
            switcher::Switcher::new().ok()
        } else {
            None
        },
        switcher_mods: 0,
        mission: mission_ui::Mission::new()?,
        lights: chrome::Lights::new(w.traffic_lights)?,
        bars: chrome::TitleBars::default(),
        location,
        recog: Recognizer::default(),
        dwell: Dwell::default(),
        started: std::time::Instant::now(),
        automations: auto::Runner::default(),
    };
    mgr.bars
        .set_backdrop(mgr.cfg.backdrop, &macoz_winapi::Caps::detect());
    mgr.register_hotkeys();
    mgr.register_extra_hotkeys();
    if let Some(front) = window_list::foreground() {
        mgr.state.recent.touch(front);
    }
    if mgr.cfg.recolor_titlebars {
        for w in window_list::list() {
            mgr.bars.apply(w.id, &mgr.cfg.blocklist);
        }
    }
    if mgr.cfg.gestures {
        if touchpad::available() {
            let ok = touchpad::register(&mgr.host);
            info!(registered = ok, "precision touchpad found");
        } else {
            info!("no precision touchpad; gestures are off");
        }
    }
    let corners = [
        mgr.cfg.corner_top_left,
        mgr.cfg.corner_top_right,
        mgr.cfg.corner_bottom_left,
        mgr.cfg.corner_bottom_right,
    ];
    if corners.iter().any(|c| *c != CornerAction::None) {
        mgr.host.set_timer(CORNER_TIMER, 120);
    }
    mgr.automations_start();
    mgr.refresh_lights();
    info!(
        hotkeys = mgr.bindings.len(),
        spaces = ?desktops::support(),
        desktops = desktops::count(),
        "window manager ready"
    );

    while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Hotkey(SWITCH_FWD_ID) => mgr.open_switcher(false),
                SurfaceEvent::Hotkey(SWITCH_BACK_ID) => mgr.open_switcher(true),
                SurfaceEvent::Hotkey(MISSION_ID) => mgr.open_mission(false),
                SurfaceEvent::Hotkey(EXPOSE_ID) => mgr.open_mission(true),
                SurfaceEvent::Hotkey(WIN_TAB_ID) => mgr.open_mission(false),
                SurfaceEvent::Hotkey(LIGHTS_ID) => {
                    mgr.cfg.traffic_lights = false;
                    mgr.lights.restore_all();
                    info!("window buttons turned off for this session; Windows' own are back");
                }
                SurfaceEvent::Hotkey(id)
                    if (auto::HOTKEY_BASE..auto::HOTKEY_BASE + 100).contains(&id) =>
                {
                    mgr.run_automation_hotkey(id)
                }
                SurfaceEvent::Hotkey(id) => mgr.on_hotkey(id),
                SurfaceEvent::Timer(auto::CHECK_TIMER) => mgr.automation_check(),
                SurfaceEvent::Timer(auto::STEP_TIMER) => mgr.automation_step(),
                SurfaceEvent::AppMessage(wm::ALT_TAB) => {
                    mgr.switcher_mods = macoz_core::keys::MOD_ALT;
                    mgr.open_switcher(false);
                }
                SurfaceEvent::AppMessage(wm::ALT_SHIFT_TAB) => {
                    mgr.switcher_mods = macoz_core::keys::MOD_ALT;
                    mgr.open_switcher(true);
                }
                SurfaceEvent::AppMessage(wm::MOVE_START) => mgr.drag_started(),
                SurfaceEvent::AppMessage(wm::MOVE_END) => mgr.drag_ended(),
                SurfaceEvent::AppMessage(wm::LOCATION_CHANGED) => mgr.refresh_lights(),
                SurfaceEvent::Timer(DRAG_TIMER) => mgr.drag_tick(),
                SurfaceEvent::Timer(SWITCH_TIMER) => mgr.switcher_tick(),
                SurfaceEvent::Timer(CORNER_TIMER) => mgr.corner_tick(),
                SurfaceEvent::Timer(LIGHTS_TIMER) => {
                    mgr.host.kill_timer(LIGHTS_TIMER);
                    mgr.refresh_lights();
                }
                SurfaceEvent::ShellHook { code, handle } => mgr.shell_event(code, handle),
                SurfaceEvent::Touchpad => mgr.touchpad(),
                SurfaceEvent::PointerMove { x, y } => {
                    if mgr.mission.is_open() {
                        mgr.mission.pointer_moved(x, y, &mut mgr.state);
                    } else {
                        mgr.lights.pointer_moved(x, y);
                    }
                }
                SurfaceEvent::PointerDown { x, y } if !mgr.mission.is_open() => {
                    mgr.lights.pointer_down(x, y)
                }
                SurfaceEvent::CaptureLost if !mgr.mission.is_open() => {
                    mgr.lights.end_press();
                    mgr.lights.pointer_left()
                }
                SurfaceEvent::PointerLeave if !mgr.mission.is_open() => mgr.lights.pointer_left(),
                SurfaceEvent::Click { x, y, .. } => {
                    if mgr.mission.is_open() {
                        mgr.mission.click(x, y, &mut mgr.state);
                    } else if mgr.lights.visible() {
                        mgr.lights.click(x, y);
                    }
                }
                SurfaceEvent::Key { vk, .. } => mgr.mission.key(vk, &mut mgr.state),
                SurfaceEvent::Deactivated => mgr.mission.close(),
                SurfaceEvent::CloseRequested => {
                    mgr.lights.restore_all();
                    mgr.bars.reset();
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    mgr.lights.restore_all();
    mgr.bars.reset();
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
