//! `macoz-dock` — the Dock surface (`plan.md` Phase 1).
//!
//! v1: one per-pixel-alpha layered window along the bottom of the primary monitor, drawn in
//! software (`knowledge.md` #24). It owns its appbar reservation, reads the window registry
//! and app inventory itself (#25), and is started and restarted by `macoz-shell`.
//!
//! The loop is event-driven: shell hooks rebuild the model, pointer moves set magnification
//! targets, and a frame timer runs only while springs are moving. At rest the dock uses no
//! CPU (`knowledge.md` §10).
//!
//! Testing aid: `MACOZ_DOCK_POINTER=<logical x from the dock centre>` pins a simulated
//! pointer, so magnification can be screenshotted in a VM that cannot hover.

#![forbid(unsafe_code)]
// A GUI program: no console window (which would also show up in the dock as a running app).
#![windows_subsystem = "windows"]

mod labels;
mod render;

use std::collections::HashMap;
use std::time::Instant;

use anyhow::{Context, Result};
use macoz_core::dock::{
    self, build_model, hit_test, layout_with, target_sizes, AppRecord, DockModel, ItemKey, Metrics,
    Spring, SpringParams, WindowRecord,
};
use macoz_core::{logging, pins, Config, Edge, WindowRegistry, WindowSource};
use macoz_winapi::appbar::AppBar;
use macoz_winapi::apps::{self, ComApartment};
use macoz_winapi::icons::IconService;
use macoz_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use macoz_winapi::menu::{self, MenuEntry};
use macoz_winapi::monitor::{self, Monitor};
use macoz_winapi::recycle_bin::{self, RecycleBinState, RecycleBinWatch};
use macoz_winapi::taskbar_watch::TaskbarWatch;
use macoz_winapi::{dpi, taskbar, tray, window_list};
use tiny_skia::Pixmap;
use tracing::{debug, info, warn};

use macoz_core::ipc::DOCK_WINDOW_CLASS;

/// Re-reads the taskbar once a second as a safety net (see `Dock::watch_taskbar`).
const SAFETY_TIMER: usize = 2;
const SAFETY_INTERVAL_MS: u32 = 1_000;
/// Polls the taskbar while it is revealed, so the dock comes down as soon as it hides.
const FOLLOW_TIMER: usize = 3;
/// Auto-hide: fires shortly after the pointer leaves, to slide the dock down.
const HIDE_TIMER: usize = 4;
const FOLLOW_INTERVAL_MS: u32 = 200;

struct Win32Windows;

impl WindowSource for Win32Windows {
    fn list(&self) -> Vec<macoz_core::WindowInfo> {
        window_list::list()
    }
    fn info(&self, id: macoz_core::WindowId) -> Option<macoz_core::WindowInfo> {
        window_list::info(id)
    }
}

/// Ask the search process to open Launchpad. The click is ours, so the grid may take the keyboard.
fn open_launchpad() {
    use macoz_core::ipc::{SPOTLIGHT_OPEN_APPS, SPOTLIGHT_WINDOW_CLASS};
    layered::allow_foreground_for(SPOTLIGHT_WINDOW_CLASS);
    if !layered::post_to_surface(SPOTLIGHT_WINDOW_CLASS, SPOTLIGHT_OPEN_APPS) {
        warn!("the search process is not running, so Launchpad cannot open");
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("dock")?;
    // With no console, a panic message would go nowhere; put it in the log. Unwinding still
    // drops the AppBar, so the reserved screen edge is released even on a panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in macoz-dock");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;

    let config = Config::load_or_create()?;
    let metrics = metrics_from(&config);
    let window = LayeredWindow::create(DOCK_WINDOW_CLASS, "Macoz Dock")?;

    let shell_hook = window_list::subscribe_to_shell_events(&window)?;
    layered::watch_shell_hook(shell_hook);
    let taskbar_created = taskbar::taskbar_created_message();
    layered::watch_taskbar_created(taskbar_created);
    // Explorer sends appbar notifications too; let them through UIPI as well.
    macoz_winapi::handle::allow_message_from_lower_privilege(
        &window,
        macoz_winapi::appbar::WM_APPBAR_CALLBACK,
    );
    if !macoz_winapi::handle::allow_message_from_lower_privilege(&window, taskbar_created) {
        warn!("could not allow TaskbarCreated through UIPI; Explorer restarts may be missed when elevated");
    }

    window.accept_dropped_files();
    let mut dock = Dock::new(window, metrics, config.dock.pinned.clone())?;
    if !config.dock.taskbar_imported {
        dock.import_taskbar_pins();
    }
    dock.apply_startup_settings(&config);
    dock.watch_taskbar();
    dock.watch_recycle_bin();
    dock.reserve_space()?;
    dock.rebuild_model();
    dock.render();
    info!(
        items = dock.model.items.len(),
        width = dock.size.0,
        height = dock.size.1,
        scale = dock.scale,
        "dock ready"
    );

    let mut load = LoadWatch::default();
    'run: while tray::pump_one() {
        let busy_from = Instant::now();
        for event in layered::drain_events() {
            load.count(&event);
            match event {
                SurfaceEvent::PointerMove { x, y } => dock.pointer_moved(x, y),
                SurfaceEvent::PointerDown { x, y } => dock.pointer_down(x, y),
                SurfaceEvent::CaptureLost => dock.capture_lost(),
                SurfaceEvent::Wheel { .. } | SurfaceEvent::AppMessage(_) => {}
                SurfaceEvent::PointerLeave => dock.pointer_left(),
                SurfaceEvent::Click { x, y, button } => dock.clicked(x, y, button),
                SurfaceEvent::Frame => {
                    let started = Instant::now();
                    dock.frame();
                    load.frame(started.elapsed());
                }
                SurfaceEvent::ShellHook { code, handle } => dock.shell_event(code, handle),
                SurfaceEvent::TaskbarCreated => dock.on_explorer_restart(),
                SurfaceEvent::TaskbarMoved => dock.taskbar_moved(),
                SurfaceEvent::RecycleBinChanged => dock.recycle_bin_changed(),
                SurfaceEvent::FilesDropped { x, y } => dock.files_dropped(x, y),
                SurfaceEvent::Timer(SAFETY_TIMER) => {
                    dock.taskbar_moved();
                    dock.reload_config();
                    dock.reload_badges();
                }
                SurfaceEvent::Timer(HIDE_TIMER) => dock.check_autohide(),
                SurfaceEvent::Timer(FOLLOW_TIMER) => dock.taskbar_moved(),
                SurfaceEvent::Timer(_) => {}
                SurfaceEvent::AppBarPositionChanged => {
                    // Auto-hide toggling (ABN_STATECHANGE) lands here too.
                    dock.taskbar_moved();
                    // E.g. the taskbar just re-hid after an Explorer restart: slide back down.
                    if let Err(err) = dock.reserve_space() {
                        warn!(error = %err, "could not renegotiate the screen edge");
                    }
                }
                SurfaceEvent::FullscreenApp(open) => dock.fullscreen_app(open),
                SurfaceEvent::DpiChanged(_) | SurfaceEvent::DisplayChanged => {
                    if let Err(err) = dock.relayout_for_display() {
                        warn!(error = %err, "could not follow the display change");
                    }
                }
                SurfaceEvent::CloseRequested => {
                    info!("close requested");
                    break 'run;
                }
                // Input-window events only reach the Spotlight process.
                _ => {}
            }
        }
        // Time a popup menu was open is the user's, not ours.
        load.busy(busy_from.elapsed().saturating_sub(dock.take_modal_time()));
    }
    // Dropping the dock drops its AppBar, which gives the reserved strip back (ABM_REMOVE).
    drop(dock);
    info!("dock exited cleanly");
    Ok(())
}

/// A left-button press on a dock item, until release.
struct Press {
    key: ItemKey,
    /// Where the press happened, in logical pixels (x from the centre line, y from the top).
    start: (f32, f32),
    dragging: bool,
}

/// Busy-loop detector: counts events and our own handling time per 10 s window, and logs
/// only a window that was busy (debug) or looks like a runaway loop (warning). Three runaway loops so far (repaint feedback,
/// replayed frame backlog, launch freeze) were found by counting events, so it stays.
#[derive(Default)]
struct LoadWatch {
    since: Option<Instant>,
    events: HashMap<&'static str, u32>,
    busy: std::time::Duration,
    frames: u32,
    frame_time: std::time::Duration,
    slowest_frame: std::time::Duration,
}

impl LoadWatch {
    const WINDOW: std::time::Duration = std::time::Duration::from_secs(10);
    /// More events than this in one window suggests a feedback loop.
    const RUNAWAY_EVENTS: u32 = 2_000;

    fn count(&mut self, event: &SurfaceEvent) {
        let name = match event {
            SurfaceEvent::PointerMove { .. } => "pointer-move",
            SurfaceEvent::PointerLeave => "pointer-leave",
            SurfaceEvent::Click { .. } => "click",
            SurfaceEvent::PointerDown { .. } => "pointer-down",
            SurfaceEvent::Frame => "frame",
            SurfaceEvent::ShellHook { .. } => "shell-hook",
            SurfaceEvent::Timer(_) => "timer",
            SurfaceEvent::TaskbarMoved => "taskbar-moved",
            SurfaceEvent::AppBarPositionChanged => "appbar",
            _ => "other",
        };
        *self.events.entry(name).or_default() += 1;
    }

    /// One animation frame (step, draw, present) and how long it took.
    fn frame(&mut self, spent: std::time::Duration) {
        self.frames += 1;
        self.frame_time += spent;
        self.slowest_frame = self.slowest_frame.max(spent);
    }

    fn busy(&mut self, spent: std::time::Duration) {
        self.busy += spent;
        let since = *self.since.get_or_insert_with(Instant::now);
        if since.elapsed() < Self::WINDOW {
            return;
        }
        let total: u32 = self.events.values().sum();
        let busy_ms = self.busy.as_millis() as u64;
        // Animations legitimately keep a debug build busy for a few seconds; a runaway loop
        // keeps it busy for most of the window, or floods it with events.
        if total > Self::RUNAWAY_EVENTS || self.busy > Self::WINDOW * 3 / 5 {
            warn!(events = ?self.events, busy_ms, "dock busy for most of the last 10 s: a runaway loop?");
        } else if self.busy > Self::WINDOW / 20 {
            debug!(events = ?self.events, busy_ms, "dock busy in the last 10 s");
        }
        if self.frames > 0 {
            debug!(
                frames = self.frames,
                avg_ms = self.frame_time.as_secs_f64() * 1000.0 / self.frames as f64,
                slowest_ms = self.slowest_frame.as_secs_f64() * 1000.0,
                "frame times in the last 10 s"
            );
        }
        *self = Self::default();
    }
}

fn metrics_from(config: &Config) -> Metrics {
    Metrics {
        icon_size: config.dock.icon_size as f32,
        magnified_size: if config.dock.magnification
            && config
                .general
                .animations
                .enabled(macoz_winapi::access::animations_enabled())
        {
            config.dock.magnified_size.max(config.dock.icon_size) as f32
        } else {
            config.dock.icon_size as f32
        },
        ..Metrics::default()
    }
}

struct Dock {
    window: LayeredWindow,
    appbar: Option<AppBar>,
    metrics: Metrics,
    pinned: Vec<String>,
    monitor: Monitor,
    scale: f32,
    /// Window size in physical pixels.
    size: (u32, u32),
    origin: (i32, i32),

    apps: Vec<AppRecord>,
    registry: WindowRegistry,
    model: DockModel,
    keys: Vec<ItemKey>,
    springs: Vec<Spring>,
    targets: Vec<f32>,
    pointer: Option<f32>,
    /// Pointer height in logical pixels from the window's top, for drags.
    pointer_y: Option<f32>,
    /// Left button held on an item: maybe a click, maybe the start of a drag.
    press: Option<Press>,
    /// Items sliding to new places after a reorder: horizontal offset springing to 0.
    shifts: HashMap<ItemKey, Spring>,
    simulated_pointer: Option<f32>,

    icon_service: IconService,
    icons: HashMap<ItemKey, Pixmap>,
    labels: labels::Labels,
    /// Icons bouncing while their app starts: when the bounce began, and how many seconds
    /// in the app showed a window (the bounce then finishes its current jump).
    bounces: HashMap<ItemKey, (Instant, Option<f32>)>,
    /// Unread notifications per posting app, from the panels process (`badges.json`).
    badge_counts: std::collections::BTreeMap<String, u32>,
    badge_mtime: Option<std::time::SystemTime>,
    /// How long popup menus held the thread since the last `take_modal_time`.
    modal_time: std::time::Duration,
    last_frame: Instant,
    pixels: Vec<u8>,

    /// How far the dock is raised above the screen edge to clear a revealed taskbar
    /// (physical pixels, animated), and where it is heading.
    lift: Spring,
    lift_target: f32,
    /// How far the taskbar wants the dock raised, before auto-hide is applied.
    taskbar_lift: f32,
    /// Settings that can change while the dock runs (config.toml is re-read, see `reload_config`).
    follow_focus: bool,
    /// Animations on (Windows' "Animation effects" and the `animations` setting): off means no
    /// launch bounce and no magnification.
    animate: bool,
    autohide: bool,
    /// An auto-hide dock is currently slid below the screen edge.
    hidden: bool,
    /// When the pointer left an auto-hide dock that is still showing: slide down at this time.
    hide_at: Option<Instant>,
    /// Modification time of the config file as last read, to notice edits.
    config_mtime: Option<std::time::SystemTime>,
    /// Last edge Windows granted, so renegotiations that change nothing stay quiet.
    reserved: Option<macoz_core::geometry::Rect>,
    taskbar_watch: Option<TaskbarWatch>,
    recycle_watch: Option<RecycleBinWatch>,
    /// What the Trash item shows: empty or full, and its menu's Empty entry.
    trash: RecycleBinState,
}

impl Dock {
    fn new(window: LayeredWindow, metrics: Metrics, pinned: Vec<String>) -> Result<Self> {
        let monitor = monitor::choose(false)?;
        let mut apps: Vec<AppRecord> = apps::list()
            .context("listing installed apps")?
            .into_iter()
            .map(|a| AppRecord {
                app_id: a.aumid,
                display_name: a.display_name,
                target_path: a.target_path,
            })
            .collect();
        add_path_pin_records(&mut apps, &pinned);
        let simulated_pointer = std::env::var("MACOZ_DOCK_POINTER")
            .ok()
            .and_then(|v| v.parse::<f32>().ok());
        if let Some(x) = simulated_pointer {
            warn!(
                x,
                "MACOZ_DOCK_POINTER set: pointer is simulated (testing only)"
            );
        }
        let mut dock = Self {
            window,
            appbar: None,
            metrics,
            pinned,
            monitor,
            scale: 1.0,
            size: (1, 1),
            origin: (0, 0),
            apps,
            registry: WindowRegistry::seed(&Win32Windows),
            model: DockModel::default(),
            keys: Vec::new(),
            springs: Vec::new(),
            targets: Vec::new(),
            pointer: simulated_pointer,
            pointer_y: None,
            press: None,
            shifts: HashMap::new(),
            simulated_pointer,
            icon_service: IconService::open()?,
            icons: HashMap::new(),
            labels: labels::Labels::new(),
            animate: true,
            bounces: HashMap::new(),
            badge_counts: std::collections::BTreeMap::new(),
            badge_mtime: None,
            modal_time: std::time::Duration::ZERO,
            last_frame: Instant::now(),
            pixels: Vec::new(),
            lift: Spring::at(0.0),
            lift_target: 0.0,
            taskbar_lift: 0.0,
            follow_focus: false,
            autohide: false,
            hidden: false,
            hide_at: None,
            config_mtime: None,
            reserved: None,
            taskbar_watch: None,
            recycle_watch: None,
            trash: recycle_bin::query().unwrap_or_default(),
        };
        dock.compute_geometry();
        Ok(dock)
    }

    /// Window rectangle: the full width of the monitor, tall enough for magnified icons,
    /// sitting on the bottom edge. Transparent pixels pass clicks through, so the width costs
    /// nothing outside the slab.
    fn compute_geometry(&mut self) {
        self.scale = self.monitor.scale();
        let width = self.monitor.rect.width().max(1) as u32;
        let height = (self.metrics.window_height() * self.scale).ceil() as u32;
        self.size = (width, height);
        self.origin = (
            self.monitor.rect.left,
            self.monitor.rect.bottom - height as i32,
        );
    }

    fn reserve_space(&mut self) -> Result<()> {
        if self.autohide {
            // An auto-hide dock takes no screen space: windows may use the full height.
            self.appbar = None;
            self.reserved = None;
            return Ok(());
        }
        if self.appbar.is_none() {
            self.appbar = Some(AppBar::register(&self.window, Edge::Bottom)?);
        }
        let thickness = (self.metrics.reserved_height() * self.scale).ceil() as i32;
        if let Some(appbar) = &self.appbar {
            let granted = appbar.reserve(thickness)?;
            if self.reserved != Some(granted) {
                self.reserved = Some(granted);
                info!(?granted, thickness, "screen edge reserved");
            }
        }
        Ok(())
    }

    /// Follow the Windows taskbar: when the auto-hidden taskbar slides up, rise above it
    /// instead of being covered (the user chose this over hiding the taskbar entirely).
    fn watch_taskbar(&mut self) {
        self.taskbar_watch = None; // unhook from an Explorer that may be gone
        match TaskbarWatch::start() {
            Ok(watch) => {
                info!("following the taskbar");
                self.taskbar_watch = Some(watch);
            }
            Err(err) => warn!(error = %err, "cannot follow the taskbar; it may cover the dock"),
        }
        self.taskbar_moved();
        // The move hook is the fast path, but on Windows its events reached the dock only
        // when something else woke the thread: a hide arrived 20+ s late, and after an
        // Explorer restart a reveal never arrived. A once-a-second read of one window rect
        // (microseconds; within the "nothing faster than 1 s at rest" budget) bounds a missed
        // event to one second of overlap. While the taskbar is up, FOLLOW_TIMER polls faster.
        self.window.set_timer(SAFETY_TIMER, SAFETY_INTERVAL_MS);
    }

    fn taskbar_moved(&mut self) {
        let rect = taskbar::rect();
        let lift = dock::taskbar_lift(self.monitor.rect, rect) as f32;
        if (lift - self.taskbar_lift).abs() >= 1.0 {
            debug!(?rect, lift, "taskbar moved");
            self.taskbar_lift = lift;
            // The move hook reliably reports the reveal, but on Windows 11 the hide reached
            // the dock only when something else woke its thread, up to 20+ s later. So while
            // the taskbar is up, and only then, re-read its position until it is down again.
            if lift > 0.0 {
                self.window.set_timer(FOLLOW_TIMER, FOLLOW_INTERVAL_MS);
            } else {
                self.window.kill_timer(FOLLOW_TIMER);
            }
            // The Windows taskbar sits on the same two screen rows an auto-hide dock would use
            // to catch the pointer, and it is on top, so it gets the pointer first. Its
            // sliding up means the pointer reached the bottom edge: reveal the dock with it,
            // and let the dock go again once the taskbar has.
            if self.autohide {
                if lift > 0.0 {
                    self.show_dock();
                } else {
                    self.hide_at = Some(
                        Instant::now()
                            + std::time::Duration::from_secs_f32(dock::AUTOHIDE_DELAY_SECS),
                    );
                    self.window.set_timer(HIDE_TIMER, 250);
                }
            }
            self.update_lift_target();
        }
    }

    /// Where the dock window should rest: above the taskbar when it is up, or pushed below the
    /// screen edge (all but a strip to catch the pointer) when an auto-hide dock is hidden.
    fn update_lift_target(&mut self) {
        let target = if self.hidden {
            -(dock::autohide_offset(self.size.1 as i32, self.scale) as f32)
        } else {
            self.taskbar_lift
        };
        if (target - self.lift_target).abs() >= 1.0 {
            self.lift_target = target;
            self.last_frame = Instant::now();
            self.window.set_animating(true);
        }
    }

    fn show_dock(&mut self) {
        self.hide_at = None;
        if self.hidden {
            self.hidden = false;
            self.update_lift_target();
        }
    }

    /// Slide an auto-hide dock down once the pointer has been away for a moment. Runs on
    /// `HIDE_TIMER`, which only exists while a hide is pending.
    fn check_autohide(&mut self) {
        let busy = self.press.is_some()
            || self.pointer.is_some()
            || !self.bounces.is_empty()
            || self.taskbar_lift > 0.0;
        if !self.autohide || self.hidden || busy {
            self.hide_at = None;
            self.window.kill_timer(HIDE_TIMER);
            return;
        }
        let at = *self.hide_at.get_or_insert_with(|| {
            Instant::now() + std::time::Duration::from_secs_f32(dock::AUTOHIDE_DELAY_SECS)
        });
        if Instant::now() >= at {
            self.hidden = true;
            self.hide_at = None;
            self.window.kill_timer(HIDE_TIMER);
            self.update_lift_target();
        }
    }

    /// Explorer restarted and threw away every appbar reservation, ours included. Without
    /// re-registering, maximized windows would slide under the dock from now on.
    fn on_explorer_restart(&mut self) {
        warn!("Explorer restarted; re-reserving the screen edge");
        // The old registration is already gone; dropping it just sends a harmless ABM_REMOVE.
        self.appbar = None;
        self.reserved = None;
        if let Err(err) = self.reserve_space() {
            warn!(error = %err, "could not re-reserve the screen edge");
        }
        self.registry.resync(&Win32Windows);
        self.watch_taskbar();
        self.watch_recycle_bin();
        self.rebuild_model();
        self.render();
    }

    /// Get out of the way of full-screen apps (games, video, presentations), and come back
    /// when they close. Windows tells appbars through `ABN_FULLSCREENAPP`.
    fn fullscreen_app(&mut self, open: bool) {
        info!(open, "full-screen app");
        self.window.set_visible(!open);
        if !open {
            self.render();
        }
    }

    fn relayout_for_display(&mut self) -> Result<()> {
        self.place_on(monitor::choose(self.follow_focus)?)
    }

    /// Put the dock on `monitor`: size and position the window, rebuild what depends on the
    /// scale, and (re)reserve the screen edge. The window moves before the edge is reserved,
    /// because Windows reserves it on whichever monitor the window is on.
    fn place_on(&mut self, monitor: Monitor) -> Result<()> {
        self.monitor = monitor;
        self.compute_geometry();
        self.icons.clear(); // icon and text pixel sizes depend on the scale
        self.labels.clear();
        self.taskbar_lift = 0.0;
        self.update_lift_target();
        self.lift = Spring::at(self.lift_target);
        self.load_icons();
        self.render();
        self.reserve_space()?;
        self.taskbar_moved();
        Ok(())
    }

    /// In follow-focus mode, move to the monitor of the window that just came to the front.
    fn follow_focus_monitor(&mut self) {
        if !self.follow_focus || self.press.is_some() {
            return;
        }
        let Ok(target) = monitor::choose(true) else {
            return;
        };
        if target.rect != self.monitor.rect {
            info!(from = ?self.monitor.rect, to = ?target.rect, "following focus to another monitor");
            if let Err(err) = self.place_on(target) {
                warn!(error = %err, "could not move the dock to the other monitor");
            }
        }
    }

    /// Settings that decide where and how the dock appears, before its first frame.
    fn apply_startup_settings(&mut self, config: &Config) {
        self.follow_focus = config.dock.monitor == macoz_core::config::DockMonitor::Focused;
        self.autohide = config.dock.autohide;
        self.config_mtime = macoz_core::paths::config_file()
            .ok()
            .and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
        if self.autohide {
            // Show briefly so the user sees where it lives, then slide away.
            self.hide_at = Some(Instant::now() + std::time::Duration::from_secs(2));
            self.window.set_timer(HIDE_TIMER, 250);
        }
        if self.follow_focus {
            if let Ok(target) = monitor::choose(true) {
                if target.rect != self.monitor.rect {
                    self.monitor = target;
                    self.compute_geometry();
                }
            }
        }
    }

    /// Re-read `config.toml` when it has changed, and apply what can change live: icon size,
    /// magnification, auto-hide, which monitor, and the pinned apps.
    fn reload_config(&mut self) {
        let Ok(path) = macoz_core::paths::config_file() else {
            return;
        };
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime.is_none() || mtime == self.config_mtime {
            return;
        }
        self.config_mtime = mtime;
        match Config::read_existing() {
            Ok(config) => self.apply_config(&config),
            // Mid-edit typo: keep running with what we have; the file is left as the user has it.
            Err(err) => {
                warn!(error = %err, "config.toml has an error; keeping the current settings")
            }
        }
    }

    fn apply_config(&mut self, config: &Config) {
        let metrics = metrics_from(config);
        self.animate = config
            .general
            .animations
            .enabled(macoz_winapi::access::animations_enabled());
        let follow = config.dock.monitor == macoz_core::config::DockMonitor::Focused;
        let mut relayout = false;
        if metrics != self.metrics {
            info!(
                icon = metrics.icon_size,
                magnified = metrics.magnified_size,
                "dock size settings changed"
            );
            self.metrics = metrics;
            self.springs = self
                .keys
                .iter()
                .map(|_| Spring::at(self.metrics.icon_size))
                .collect();
            relayout = true;
        }
        if follow != self.follow_focus {
            info!(follow, "dock monitor setting changed");
            self.follow_focus = follow;
            relayout = true;
        }
        if config.dock.autohide != self.autohide {
            info!(
                autohide = config.dock.autohide,
                "dock auto-hide setting changed"
            );
            self.autohide = config.dock.autohide;
            self.hidden = false;
            self.hide_at = None;
            if self.autohide {
                self.hide_at = Some(Instant::now());
                self.window.set_timer(HIDE_TIMER, 250);
            }
            relayout = true;
        }
        if config.dock.pinned != self.pinned {
            self.pinned = config.dock.pinned.clone();
            let mut apps = std::mem::take(&mut self.apps);
            add_path_pin_records(&mut apps, &self.pinned);
            self.apps = apps;
            self.rebuild_model();
        }
        if relayout {
            let target = monitor::choose(self.follow_focus).unwrap_or(self.monitor);
            if let Err(err) = self.place_on(target) {
                warn!(error = %err, "could not apply the new dock settings");
            }
            self.retarget();
        }
    }

    /// Rebuild the row from the registry, keeping each surviving item's spring so nothing
    /// jumps when an app opens or closes.
    fn rebuild_model(&mut self) {
        let windows: Vec<WindowRecord> = self
            .registry
            .windows()
            // The dock's own windows (a Windows confirmation dialog it opened, say) are not apps.
            .filter(|w| w.pid != std::process::id())
            .map(|w| WindowRecord {
                id: w.id,
                aumid: window_list::app_user_model_id(w.id),
                executable: w.executable.clone(),
                title: w.title.clone(),
                minimized: w.minimized,
            })
            .collect();
        let model = build_model(&self.pinned, &self.apps, &windows).with_trash();

        let old: HashMap<ItemKey, Spring> = self
            .keys
            .iter()
            .cloned()
            .zip(self.springs.iter().copied())
            .collect();
        self.keys = model.items.iter().map(|i| i.key.clone()).collect();
        self.springs = self
            .keys
            .iter()
            .map(|k| {
                old.get(k)
                    .copied()
                    .unwrap_or(Spring::at(self.metrics.icon_size))
            })
            .collect();
        self.model = model;
        self.load_icons();
        self.retarget();
    }

    fn load_icons(&mut self) {
        let px = (self.metrics.magnified_size * self.scale).round() as u32;
        for item in &self.model.items {
            if self.icons.contains_key(&item.key) {
                continue;
            }
            if item.key == ItemKey::Launchpad {
                let pixmap = if macoz_winapi::icons::macoz_icons() {
                    macoz_core::icon_art::render(macoz_core::icon_art::Art::Launchpad, px).and_then(
                        |a| {
                            render::icon_pixmap(&macoz_core::CachedIcon {
                                width: a.width,
                                height: a.height,
                                rgba: a.data,
                            })
                        },
                    )
                } else {
                    render::launchpad_icon(px)
                };
                if let Some(pixmap) = pixmap {
                    self.icons.insert(item.key.clone(), pixmap);
                }
                continue;
            }
            let icon = match &item.key {
                ItemKey::App(id) => match pins::path_pin_target(id) {
                    Some(path) => self.icon_service.file(path, px, true),
                    None => self.icon_service.app(id, px, true),
                },
                ItemKey::Executable(path) => self.icon_service.file(path, px, true),
                ItemKey::Trash => self.icon_service.recycle_bin(!self.trash.is_empty(), px),
                ItemKey::Launchpad => continue,
            };
            match icon {
                Ok(icon) => {
                    if let Some(pixmap) = render::icon_pixmap(&icon) {
                        self.icons.insert(item.key.clone(), pixmap);
                    }
                }
                Err(err) => {
                    debug!(label = %item.label, error = %err, "no icon; using a placeholder")
                }
            }
        }
    }

    fn retarget(&mut self) {
        let pointer = self.simulated_pointer.or(self.pointer);
        self.targets = target_sizes(&self.model, pointer, &self.metrics);
        self.last_frame = Instant::now();
        self.window.set_animating(true);
    }

    fn current_sizes(&self) -> Vec<f32> {
        self.springs.iter().map(|s| s.value).collect()
    }

    fn layout(&self) -> dock::Layout {
        layout_with(&self.current_sizes(), &self.model.separators, &self.metrics)
    }

    /// Client pixel x → logical x relative to the dock's centre line.
    fn logical_x(&self, x: i32) -> f32 {
        (x as f32 - self.size.0 as f32 / 2.0) / self.scale
    }

    fn pointer_moved(&mut self, x: i32, y: i32) {
        // Windows sends a synthetic WM_MOUSEMOVE whenever the window under a resting pointer
        // is repainted. Answering it with another frame kept the dock rendering forever
        // (39 % CPU with the pointer parked on the dock), so only a real move retargets.
        let (x, y) = (Some(self.logical_x(x)), Some(y as f32 / self.scale));
        if self.pointer == x && self.pointer_y == y {
            return;
        }
        self.pointer = x;
        self.pointer_y = y;
        self.show_dock();
        self.drag_moved();
        self.retarget();
    }

    fn pointer_left(&mut self) {
        if self.press.as_ref().is_some_and(|p| p.dragging) {
            return; // captured: the drag continues outside the window
        }
        self.pointer = None;
        self.pointer_y = None;
        self.retarget();
        if self.autohide {
            self.hide_at = Some(
                Instant::now() + std::time::Duration::from_secs_f32(dock::AUTOHIDE_DELAY_SECS),
            );
            self.window.set_timer(HIDE_TIMER, 250);
        }
    }

    fn pointer_down(&mut self, x: i32, y: i32) {
        let lx = self.logical_x(x);
        let ly = y as f32 / self.scale;
        let layout = self.layout();
        self.press = hit_test(&layout, lx, &self.metrics)
            .and_then(|i| self.model.items.get(i))
            .map(|item| Press {
                key: item.key.clone(),
                start: (lx, ly),
                dragging: false,
            });
    }

    /// Top of the slab in logical pixels from the window's top.
    fn slab_top(&self) -> f32 {
        let m = &self.metrics;
        self.size.1 as f32 / self.scale - m.edge_margin - m.slab_height()
    }

    /// Dropping here would take the dragged item out of the dock.
    fn in_remove_zone(&self) -> bool {
        self.pointer_y
            .is_some_and(|y| y < self.slab_top() - dock::REMOVE_DISTANCE)
    }

    /// Start a drag once the pointer has travelled far enough, then keep the dragged pinned
    /// item's place in the row under the pointer.
    fn drag_moved(&mut self) {
        let (Some(x), Some(y)) = (self.pointer, self.pointer_y) else {
            return;
        };
        let pinned = self.model.pinned_count();
        let Some(press) = self.press.as_mut() else {
            return;
        };
        if !press.dragging {
            let (sx, sy) = press.start;
            let far = (x - sx).hypot(y - sy) >= dock::DRAG_THRESHOLD;
            let index = self.model.items.iter().position(|i| i.key == press.key);
            let draggable =
                matches!(press.key, ItemKey::App(_)) && index.is_some_and(|i| i < pinned);
            if !(far && draggable) {
                return;
            }
            press.dragging = true;
            debug!(key = ?press.key, "drag started");
        }
        let key = press.key.clone();
        let layout = self.layout();
        let Some(target) = dock::drop_index(&layout, pinned, x) else {
            return;
        };
        let Some(current) = self.model.items.iter().position(|i| i.key == key) else {
            return;
        };
        if target == current {
            return;
        }
        let (ItemKey::App(from_id), ItemKey::App(to_id)) = (&key, &self.model.items[target].key)
        else {
            return;
        };
        let pos = |id: &str| self.pinned.iter().position(|p| p.eq_ignore_ascii_case(id));
        let (Some(from), Some(to)) = (pos(from_id), pos(to_id)) else {
            return;
        };
        // Everything that moves slides from where it was drawn to its new place.
        let before: HashMap<ItemKey, f32> = self
            .keys
            .iter()
            .cloned()
            .zip(layout.slots.iter().map(|s| s.center_x))
            .collect();
        self.pinned = dock::move_item(&self.pinned, from, to);
        self.rebuild_model();
        let after = self.layout();
        for (k, slot) in self.keys.iter().zip(&after.slots) {
            let Some(old) = before.get(k) else { continue };
            let carried = self.shifts.get(k).map_or(0.0, |s| s.value);
            let shift = old + carried - slot.center_x;
            if shift.abs() >= 0.5 {
                self.shifts.insert(k.clone(), Spring::at(shift));
            }
        }
    }

    /// Drop: keep the new order, or take the item out of the dock if it was dragged well
    /// above it. Either way the pinned list is saved.
    fn finish_drag(&mut self, press: Press, allow_remove: bool) {
        if allow_remove && self.in_remove_zone() {
            if let ItemKey::App(id) = &press.key {
                self.pinned = dock::toggle_pin(&self.pinned, id);
                info!(app = %id, "removed from the dock by dragging it out");
            }
        } else {
            info!("dock items reordered");
        }
        if let Err(err) = save_pins(&self.pinned, false) {
            warn!(error = %err, "could not save the pinned items");
        }
        self.rebuild_model();
        // Slide the dropped icon from under the pointer into its slot instead of snapping.
        if let (Some(x), Some(i)) = (self.pointer, self.keys.iter().position(|k| *k == press.key)) {
            if let Some(slot) = self.layout().slots.get(i) {
                self.shifts
                    .insert(press.key.clone(), Spring::at(x - slot.center_x));
            }
        }
        self.retarget();
    }

    fn capture_lost(&mut self) {
        if let Some(press) = self.press.take() {
            if press.dragging {
                self.finish_drag(press, false);
            }
        }
    }

    fn frame(&mut self) {
        let now = Instant::now();
        let dt = (now - self.last_frame).as_secs_f32().min(0.1);
        self.last_frame = now;

        let mut settled = true;
        for (spring, target) in self.springs.iter_mut().zip(&self.targets) {
            spring.step(*target, SpringParams::DOCK_MAGNIFY, dt);
            if spring.is_settled(*target) {
                *spring = Spring::at(*target);
            } else {
                settled = false;
            }
        }
        self.lift
            .step(self.lift_target, SpringParams::DOCK_MAGNIFY, dt);
        if self.lift.is_settled(self.lift_target) {
            self.lift = Spring::at(self.lift_target);
        } else {
            settled = false;
        }
        self.shifts.retain(|_, spring| {
            spring.step(0.0, SpringParams::DOCK_MAGNIFY, dt);
            !spring.is_settled(0.0)
        });
        if !self.shifts.is_empty() || self.press.as_ref().is_some_and(|p| p.dragging) {
            settled = false;
        }
        self.render();
        if !self.step_bounces() {
            settled = false;
        }
        if settled {
            self.window.set_animating(false);
        }
    }

    fn render(&mut self) {
        let mut layout = self.layout();
        let running: Vec<bool> = self.model.items.iter().map(|i| i.is_running()).collect();
        let pointer = self.simulated_pointer.or(self.pointer);
        let badge_texts: Vec<Option<String>> = self
            .model
            .items
            .iter()
            .map(|item| self.badge_for(&item.key))
            .collect();
        let badges: Vec<Option<tiny_skia::Pixmap>> = badge_texts
            .iter()
            .map(|t| {
                t.as_ref()
                    .and_then(|t| self.labels.badge_text(t, 11.0 * self.scale))
            })
            .collect();
        let mut offsets = self.bounce_offsets();
        let dragged = self
            .press
            .as_ref()
            .filter(|p| p.dragging)
            .and_then(|p| self.keys.iter().position(|k| *k == p.key));
        let hovered = dock::hovered(&layout, pointer, &self.metrics);

        // Sliding items, and the dragged one under the pointer (lifted as far as the window
        // has room for; it cannot be drawn outside the dock's window).
        for (i, slot) in layout.slots.iter_mut().enumerate() {
            if let Some(spring) = self.keys.get(i).and_then(|k| self.shifts.get(k)) {
                slot.center_x += spring.value;
            }
        }
        let mut label_text = None;
        if let (Some(i), Some(x), Some(y)) = (dragged, pointer, self.pointer_y) {
            layout.slots[i].center_x = x;
            let m = &self.metrics;
            let lift = (self.slab_top() + m.padding - y).clamp(0.0, m.label_gap + m.label_height);
            offsets[i] = offsets[i].max(lift);
            if self.in_remove_zone() {
                label_text = Some((i, "Remove".to_string()));
            }
        } else if let Some(i) = hovered.filter(|&i| offsets.get(i).copied().unwrap_or(0.0) == 0.0) {
            label_text = self.model.items.get(i).map(|item| (i, item.label.clone()));
        }
        let label = label_text.and_then(|(i, text)| {
            let key = self.keys.get(i)?;
            let pixmap = self.labels.get(key, &text, &self.metrics, self.scale)?;
            Some((i, pixmap))
        });
        let frame = render::Frame {
            width: self.size.0,
            height: self.size.1,
            scale: self.scale,
            metrics: &self.metrics,
            layout: &layout,
            keys: &self.keys,
            running: &running,
            icons: &self.icons,
            label,
            offsets: &offsets,
            badges: &badges,
            edge_strip: self.hidden,
            margin_catch: self.autohide && !self.hidden,
        };
        if render::draw(&frame, &mut self.pixels).is_none() {
            warn!("could not draw a frame");
            return;
        }
        if let Err(err) = self.window.present(
            self.origin.0,
            self.origin.1 - self.lift.value.round() as i32,
            self.size.0 as i32,
            self.size.1 as i32,
            &self.pixels,
        ) {
            warn!(error = %err, "could not present a frame");
        }
    }

    fn shell_event(&mut self, code: u32, handle: isize) {
        let change = self
            .registry
            .apply(&Win32Windows, macoz_core::ShellEvent::decode(code, handle));
        if change != macoz_core::window_registry::Change::Ignored {
            self.rebuild_model();
        }
        if matches!(change, macoz_core::window_registry::Change::FocusChanged(_)) {
            self.follow_focus_monitor();
        }
    }

    fn clicked(&mut self, x: i32, y: i32, button: Button) {
        debug!(x, y, ?button, "click");
        if button == Button::Left {
            if let Some(press) = self.press.take() {
                if press.dragging {
                    self.finish_drag(press, true);
                    return;
                }
            }
        }
        let layout = self.layout();
        let Some(index) = hit_test(&layout, self.logical_x(x), &self.metrics) else {
            return;
        };
        let Some(item) = self.model.items.get(index).cloned() else {
            return;
        };
        if button == Button::Right {
            self.show_menu(index, &item, &layout);
            return;
        }

        if item.is_running() {
            let foreground = window_list::foreground();
            match foreground.filter(|f| item.windows.contains(f)) {
                // Clicking the app that is already in front minimizes it, as the taskbar does.
                Some(front) => window_list::minimize(front),
                None => {
                    let target = item.windows[0];
                    if !window_list::activate(target) {
                        warn!(label = %item.label, "Windows refused to bring the window forward");
                    }
                }
            }
        } else if let ItemKey::App(id) = &item.key {
            info!(label = %item.label, "launching");
            launch_pin(id);
            self.start_bounce(&item.key);
        } else if item.key == ItemKey::Trash {
            recycle_bin::open_detached();
        } else if item.key == ItemKey::Launchpad {
            open_launchpad();
        }
    }

    /// The item's right-click menu, opened above its icon like the hover label.
    fn show_menu(&mut self, index: usize, item: &dock::DockItem, layout: &dock::Layout) {
        let Some(slot) = layout.slots.get(index) else {
            return;
        };
        let titles: Vec<_> = item
            .windows
            .iter()
            .map(|id| {
                let title = self
                    .registry
                    .windows()
                    .find(|w| w.id == *id)
                    .map(|w| w.title.clone())
                    .unwrap_or_default();
                (*id, title)
            })
            .collect();
        let lines = if item.key == ItemKey::Trash {
            dock::trash_menu(self.trash.is_empty())
        } else if item.key == ItemKey::Launchpad {
            dock::launchpad_menu()
        } else {
            dock::context_menu(item, &titles, window_list::foreground())
        };
        let entries: Vec<MenuEntry> = lines
            .iter()
            .map(|line| match line {
                dock::MenuLine::Command {
                    text,
                    checked,
                    enabled,
                    ..
                } => MenuEntry::Item {
                    text: text.clone(),
                    checked: *checked,
                    enabled: *enabled,
                },
                dock::MenuLine::Separator => MenuEntry::Separator,
            })
            .collect();

        // Same geometry as the renderer: icons grow up from a baseline inside the slab.
        let (s, m) = (self.scale, &self.metrics);
        let slab_top = self.size.1 as f32 - (m.edge_margin + m.slab_height()) * s;
        let icon_top = slab_top + (m.padding + m.icon_size) * s - slot.size * s;
        let window_top = self.origin.1 - self.lift.value.round() as i32;
        let x = self.origin.0 + (self.size.0 as f32 / 2.0 + slot.center_x * s).round() as i32;
        let y = window_top + (icon_top - m.label_gap * s).round() as i32;

        // The menu runs a modal loop and the dock does not repaint meanwhile: settle the
        // magnification and drop the label first, as the pointer is about to leave.
        self.pointer = None;
        self.retarget();
        self.render();

        debug!(label = %item.label, x, y, "context menu open");
        let opened = Instant::now();
        let chosen = menu::popup(&self.window, &entries, x, y);
        self.modal_time += opened.elapsed();
        debug!(label = %item.label, ?chosen, "context menu closed");
        let Some(chosen) = chosen else {
            return;
        };
        let Some(dock::MenuLine::Command { command, .. }) = lines.get(chosen) else {
            return;
        };
        match command {
            dock::MenuCommand::Activate(id) => {
                if !window_list::activate(*id) {
                    warn!(label = %item.label, "Windows refused to bring the window forward");
                }
            }
            dock::MenuCommand::Open => match &item.key {
                ItemKey::App(id) => {
                    info!(label = %item.label, "launching");
                    launch_pin(id);
                    self.start_bounce(&item.key);
                }
                ItemKey::Trash => recycle_bin::open_detached(),
                ItemKey::Launchpad => open_launchpad(),
                ItemKey::Executable(_) => {}
            },
            dock::MenuCommand::EmptyTrash => {
                info!(
                    items = self.trash.items,
                    "emptying the recycle bin (Windows will confirm)"
                );
                recycle_bin::empty_detached();
            }
            dock::MenuCommand::TogglePin => {
                if let ItemKey::App(id) = &item.key {
                    self.pinned = dock::toggle_pin(&self.pinned, id);
                    info!(label = %item.label, pinned = !item.pinned, "keep in dock changed");
                    if let Err(err) = save_pins(&self.pinned, false) {
                        warn!(error = %err, "could not save the pinned items");
                    }
                    self.rebuild_model();
                }
            }
            dock::MenuCommand::Quit => {
                info!(label = %item.label, windows = item.windows.len(), "quitting");
                for id in &item.windows {
                    window_list::close(*id);
                }
            }
        }
    }

    /// First run: start from the apps pinned to the Windows taskbar instead of the built-in
    /// defaults. If none can be read or matched, the defaults stay. Either way it is done once.
    fn import_taskbar_pins(&mut self) {
        let imported = taskbar::pinned_apps_blob()
            .map(|blob| pins::pins_from_taskband(&blob, &self.apps))
            .unwrap_or_default();
        if imported.is_empty() {
            info!("no Windows taskbar pins to import; keeping the default pins");
        } else {
            info!(
                count = imported.len(),
                "imported the Windows taskbar's pinned apps"
            );
            self.pinned = imported;
        }
        if let Err(err) = save_pins(&self.pinned, true) {
            warn!(error = %err, "could not save the imported pins");
        }
    }

    /// Programs dropped on the dock become pins, placed where they were dropped. Shortcuts
    /// are followed to their program; anything that is not a program is ignored.
    fn files_dropped(&mut self, x: i32, _y: i32) {
        let paths = layered::take_dropped_files();
        let layout = self.layout();
        let at = self.logical_x(x);
        let pinned_items = self.model.pinned_count();
        let slot = layout
            .slots
            .iter()
            .take(pinned_items)
            .filter(|s| s.center_x < at)
            .count();
        let before = self
            .model
            .items
            .get(slot)
            .filter(|_| slot < pinned_items)
            .and_then(|i| match &i.key {
                ItemKey::App(id) => Some(id.clone()),
                _ => None,
            });

        let mut added = 0;
        for path in &paths {
            let Some(program) = apps::program_from_dropped_file(path) else {
                info!(%path, "not a program: only .exe files and shortcuts to them can be pinned");
                continue;
            };
            let id = match pins::pin_for_target(&program, &self.apps) {
                pins::DropPin::Installed(id) => id,
                pins::DropPin::Path(id) => {
                    add_path_pin_records(&mut self.apps, std::slice::from_ref(&id));
                    id
                }
            };
            info!(%path, pin = %id, "pinned a dropped program");
            self.pinned = pins::insert_pin(&self.pinned, &id, before.as_deref());
            added += 1;
        }
        if added > 0 {
            if let Err(err) = save_pins(&self.pinned, false) {
                warn!(error = %err, "could not save the pinned items");
            }
            self.rebuild_model();
        }
    }

    /// Follow the Recycle Bin so the Trash icon shows full or empty. Re-registered after an
    /// Explorer restart, which drops shell change notifications.
    fn watch_recycle_bin(&mut self) {
        self.recycle_watch = None;
        match RecycleBinWatch::start(&self.window) {
            Ok(watch) => self.recycle_watch = Some(watch),
            Err(err) => {
                warn!(error = %err, "cannot follow the recycle bin; the trash icon may be stale")
            }
        }
        self.recycle_bin_changed();
    }

    fn recycle_bin_changed(&mut self) {
        let state = match recycle_bin::query() {
            Ok(state) => state,
            Err(err) => {
                debug!(error = %err, "could not read the recycle bin");
                return;
            }
        };
        let flipped = state.is_empty() != self.trash.is_empty();
        self.trash = state;
        if flipped {
            debug!(items = state.items, "trash changed between empty and full");
            self.icons.remove(&ItemKey::Trash);
            self.load_icons();
            self.render();
        }
    }

    /// Re-read the badge counts when the panels process has written a new file.
    fn reload_badges(&mut self) {
        let Some(path) = macoz_winapi::notifications::badge_file() else {
            return;
        };
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime == self.badge_mtime {
            return;
        }
        self.badge_mtime = mtime;
        let counts = macoz_winapi::notifications::read_badges();
        if counts != self.badge_counts {
            debug!(apps = counts.len(), "notification badges changed");
            self.badge_counts = counts;
            self.render();
        }
    }

    /// The badge text for a dock item: unread notifications posted by its app.
    fn badge_for(&self, key: &ItemKey) -> Option<String> {
        let ItemKey::App(id) = key else { return None };
        let total: u32 = self
            .badge_counts
            .iter()
            .filter(|(posted, _)| macoz_core::notifications::badge_matches(id, posted))
            .map(|(_, n)| *n)
            .sum();
        (total > 0).then(|| macoz_core::notifications::badge_text(total))
    }

    fn take_modal_time(&mut self) -> std::time::Duration {
        std::mem::take(&mut self.modal_time)
    }

    /// Start (or restart) the launch bounce for an item, as macOS does while an app opens.
    fn start_bounce(&mut self, key: &ItemKey) {
        // Reduced motion: no bouncing icons.
        if !self.animate {
            return;
        }
        self.bounces.insert(key.clone(), (Instant::now(), None));
        self.last_frame = Instant::now();
        self.window.set_animating(true);
    }

    /// Mark bounces whose app now has a window, drop finished ones. True when none is left.
    fn step_bounces(&mut self) -> bool {
        let now = Instant::now();
        let running: Vec<&ItemKey> = self
            .model
            .items
            .iter()
            .filter(|i| i.is_running())
            .map(|i| &i.key)
            .collect();
        let m = &self.metrics;
        self.bounces.retain(|key, (start, stop)| {
            let t = (now - *start).as_secs_f32();
            if stop.is_none() && running.contains(&key) {
                *stop = Some(t);
            }
            dock::bounce_offset(t, *stop, m).is_some()
        });
        self.bounces.is_empty()
    }

    /// Height of each item's icon above its resting place, in logical pixels.
    fn bounce_offsets(&self) -> Vec<f32> {
        let now = Instant::now();
        self.keys
            .iter()
            .map(|key| {
                self.bounces
                    .get(key)
                    .and_then(|(start, stop)| {
                        dock::bounce_offset((now - *start).as_secs_f32(), *stop, &self.metrics)
                    })
                    .unwrap_or(0.0)
            })
            .collect()
    }
}

/// Write the pinned items to `config.toml`, re-reading it first so settings another Macoz
/// process changed meanwhile are kept. `imported` also records that the taskbar's pins have
/// been copied (they are copied once).
fn save_pins(pinned: &[String], imported: bool) -> Result<()> {
    let mut config = Config::load_or_create()?;
    config.dock.pinned = pinned.to_vec();
    config.dock.taskbar_imported |= imported;
    config.save()
}

/// Make path pins (`path:C:\...\tool.exe`) look like apps: a record per pin whose program
/// still exists, so it shows, launches and recognises its windows like an installed app.
fn add_path_pin_records(apps: &mut Vec<AppRecord>, pinned: &[String]) {
    for pin in pinned {
        let Some(record) = pins::path_pin_record(pin) else {
            continue;
        };
        let exists = record
            .target_path
            .as_deref()
            .is_some_and(|p| std::path::Path::new(p).is_file());
        if exists && !apps.iter().any(|a| a.app_id.eq_ignore_ascii_case(pin)) {
            apps.push(record);
        }
    }
}

/// Start an app by pin: a path pin opens its program, anything else is an AppsFolder app.
fn launch_pin(id: &str) {
    match pins::path_pin_target(id) {
        Some(path) => apps::shell_open_detached(path.to_string()),
        None => apps::launch_detached(id),
    }
}
