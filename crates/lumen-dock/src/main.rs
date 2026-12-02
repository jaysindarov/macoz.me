//! `lumen-dock` — the Dock surface (`plan.md` Phase 1).
//!
//! v1: one per-pixel-alpha layered window along the bottom of the primary monitor, drawn in
//! software (`knowledge.md` #24). It owns its appbar reservation, reads the window registry
//! and app inventory itself (#25), and is started and restarted by `lumen-shell`.
//!
//! The loop is event-driven: shell hooks rebuild the model, pointer moves set magnification
//! targets, and a frame timer runs only while springs are moving. At rest the dock uses no
//! CPU (`knowledge.md` §10).
//!
//! Testing aid: `LUMEN_DOCK_POINTER=<logical x from the dock centre>` pins a simulated
//! pointer, so magnification can be screenshotted in a VM that cannot hover.

#![forbid(unsafe_code)]
// A GUI program: no console window (which would also show up in the dock as a running app).
#![windows_subsystem = "windows"]

mod labels;
mod render;

use std::collections::HashMap;
use std::time::Instant;

use anyhow::{Context, Result};
use lumen_core::dock::{
    self, build_model, hit_test, layout_with, target_sizes, AppRecord, DockModel, ItemKey, Metrics,
    Spring, SpringParams, WindowRecord,
};
use lumen_core::{logging, Config, Edge, WindowRegistry, WindowSource};
use lumen_winapi::appbar::AppBar;
use lumen_winapi::apps::{self, ComApartment};
use lumen_winapi::icons::IconService;
use lumen_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use lumen_winapi::menu::{self, MenuEntry};
use lumen_winapi::monitor::{self, Monitor};
use lumen_winapi::taskbar_watch::TaskbarWatch;
use lumen_winapi::{dpi, taskbar, tray, window_list};
use tiny_skia::Pixmap;
use tracing::{debug, info, warn};

use lumen_core::ipc::DOCK_WINDOW_CLASS;

/// Re-reads the taskbar once a second as a safety net (see `Dock::watch_taskbar`).
const SAFETY_TIMER: usize = 2;
const SAFETY_INTERVAL_MS: u32 = 1_000;
/// Polls the taskbar while it is revealed, so the dock comes down as soon as it hides.
const FOLLOW_TIMER: usize = 3;
const FOLLOW_INTERVAL_MS: u32 = 200;

struct Win32Windows;

impl WindowSource for Win32Windows {
    fn list(&self) -> Vec<lumen_core::WindowInfo> {
        window_list::list()
    }
    fn info(&self, id: lumen_core::WindowId) -> Option<lumen_core::WindowInfo> {
        window_list::info(id)
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("dock")?;
    // With no console, a panic message would go nowhere; put it in the log. Unwinding still
    // drops the AppBar, so the reserved screen edge is released even on a panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in lumen-dock");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;

    let config = Config::load_or_create()?;
    let metrics = metrics_from(&config);
    let window = LayeredWindow::create(DOCK_WINDOW_CLASS, "Lumen Dock")?;

    let shell_hook = window_list::subscribe_to_shell_events(&window)?;
    layered::watch_shell_hook(shell_hook);
    let taskbar_created = taskbar::taskbar_created_message();
    layered::watch_taskbar_created(taskbar_created);
    // Explorer sends appbar notifications too; let them through UIPI as well.
    lumen_winapi::handle::allow_message_from_lower_privilege(
        &window,
        lumen_winapi::appbar::WM_APPBAR_CALLBACK,
    );
    if !lumen_winapi::handle::allow_message_from_lower_privilege(&window, taskbar_created) {
        warn!("could not allow TaskbarCreated through UIPI; Explorer restarts may be missed when elevated");
    }

    let mut dock = Dock::new(window, metrics, config.dock.pinned.clone())?;
    dock.watch_taskbar();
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
                SurfaceEvent::Timer(SAFETY_TIMER) => dock.taskbar_moved(),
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
        magnified_size: if config.dock.magnification {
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
    simulated_pointer: Option<f32>,

    icon_service: IconService,
    icons: HashMap<ItemKey, Pixmap>,
    labels: labels::Labels,
    /// Icons bouncing while their app starts: when the bounce began, and how many seconds
    /// in the app showed a window (the bounce then finishes its current jump).
    bounces: HashMap<ItemKey, (Instant, Option<f32>)>,
    /// How long popup menus held the thread since the last `take_modal_time`.
    modal_time: std::time::Duration,
    last_frame: Instant,
    pixels: Vec<u8>,

    /// How far the dock is raised above the screen edge to clear a revealed taskbar
    /// (physical pixels, animated), and where it is heading.
    lift: Spring,
    lift_target: f32,
    /// Last edge Windows granted, so renegotiations that change nothing stay quiet.
    reserved: Option<lumen_core::geometry::Rect>,
    taskbar_watch: Option<TaskbarWatch>,
}

impl Dock {
    fn new(window: LayeredWindow, metrics: Metrics, pinned: Vec<String>) -> Result<Self> {
        let monitor = monitor::primary()?;
        let apps = apps::list()
            .context("listing installed apps")?
            .into_iter()
            .map(|a| AppRecord {
                app_id: a.aumid,
                display_name: a.display_name,
                target_path: a.target_path,
            })
            .collect();
        let simulated_pointer = std::env::var("LUMEN_DOCK_POINTER")
            .ok()
            .and_then(|v| v.parse::<f32>().ok());
        if let Some(x) = simulated_pointer {
            warn!(
                x,
                "LUMEN_DOCK_POINTER set: pointer is simulated (testing only)"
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
            simulated_pointer,
            icon_service: IconService::open()?,
            icons: HashMap::new(),
            labels: labels::Labels::new(),
            bounces: HashMap::new(),
            modal_time: std::time::Duration::ZERO,
            last_frame: Instant::now(),
            pixels: Vec::new(),
            lift: Spring::at(0.0),
            lift_target: 0.0,
            reserved: None,
            taskbar_watch: None,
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
        let target = dock::taskbar_lift(self.monitor.rect, rect) as f32;
        if (target - self.lift_target).abs() >= 1.0 {
            debug!(?rect, target, "taskbar moved");
            self.lift_target = target;
            self.last_frame = Instant::now();
            self.window.set_animating(true);
            // The move hook reliably reports the reveal, but on Windows 11 the hide reached
            // the dock only when something else woke its thread, up to 20+ s later. So while
            // the taskbar is up, and only then, re-read its position until it is down again.
            if target > 0.0 {
                self.window.set_timer(FOLLOW_TIMER, FOLLOW_INTERVAL_MS);
            } else {
                self.window.kill_timer(FOLLOW_TIMER);
            }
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
        self.monitor = monitor::primary()?;
        self.compute_geometry();
        self.icons.clear(); // icon and text pixel sizes depend on the scale
        self.labels.clear();
        self.reserve_space()?;
        self.load_icons();
        self.render();
        Ok(())
    }

    /// Rebuild the row from the registry, keeping each surviving item's spring so nothing
    /// jumps when an app opens or closes.
    fn rebuild_model(&mut self) {
        let windows: Vec<WindowRecord> = self
            .registry
            .windows()
            .map(|w| WindowRecord {
                id: w.id,
                aumid: window_list::app_user_model_id(w.id),
                executable: w.executable.clone(),
                title: w.title.clone(),
                minimized: w.minimized,
            })
            .collect();
        let model = build_model(&self.pinned, &self.apps, &windows);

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
            let icon = match &item.key {
                ItemKey::App(id) => self.icon_service.app(id, px, true),
                ItemKey::Executable(path) => self.icon_service.file(path, px, true),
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
        layout_with(
            &self.current_sizes(),
            self.model.separator_before,
            &self.metrics,
        )
    }

    /// Client pixel x → logical x relative to the dock's centre line.
    fn logical_x(&self, x: i32) -> f32 {
        (x as f32 - self.size.0 as f32 / 2.0) / self.scale
    }

    fn pointer_moved(&mut self, x: i32, _y: i32) {
        // Windows sends a synthetic WM_MOUSEMOVE whenever the window under a resting pointer
        // is repainted. Answering it with another frame kept the dock rendering forever
        // (39 % CPU with the pointer parked on the dock), so only a real move retargets.
        let x = Some(self.logical_x(x));
        if self.pointer == x {
            return;
        }
        self.pointer = x;
        self.retarget();
    }

    fn pointer_left(&mut self) {
        self.pointer = None;
        self.retarget();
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
        self.render();
        if !self.step_bounces() {
            settled = false;
        }
        if settled {
            self.window.set_animating(false);
        }
    }

    fn render(&mut self) {
        let layout = self.layout();
        let running: Vec<bool> = self.model.items.iter().map(|i| i.is_running()).collect();
        let pointer = self.simulated_pointer.or(self.pointer);
        let offsets = self.bounce_offsets();
        let label = dock::hovered(&layout, pointer, &self.metrics)
            .filter(|&i| offsets.get(i).copied().unwrap_or(0.0) == 0.0)
            .and_then(|i| {
                let item = self.model.items.get(i)?;
                let text = self
                    .labels
                    .get(&item.key, &item.label, &self.metrics, self.scale)?;
                Some((i, text))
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
            .apply(&Win32Windows, lumen_core::ShellEvent::decode(code, handle));
        if change != lumen_core::window_registry::Change::Ignored {
            self.rebuild_model();
        }
    }

    fn clicked(&mut self, x: i32, y: i32, button: Button) {
        debug!(x, y, ?button, "click");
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
            apps::launch_detached(id);
            self.start_bounce(&item.key);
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
        let lines = dock::context_menu(item, &titles, window_list::foreground());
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
            dock::MenuCommand::Open => {
                if let ItemKey::App(id) = &item.key {
                    info!(label = %item.label, "launching");
                    apps::launch_detached(id);
                    self.start_bounce(&item.key);
                }
            }
            dock::MenuCommand::TogglePin => {
                if let ItemKey::App(id) = &item.key {
                    self.pinned = dock::toggle_pin(&self.pinned, id);
                    info!(label = %item.label, pinned = !item.pinned, "keep in dock changed");
                    if let Err(err) = save_pins(&self.pinned) {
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

    fn take_modal_time(&mut self) -> std::time::Duration {
        std::mem::take(&mut self.modal_time)
    }

    /// Start (or restart) the launch bounce for an item, as macOS does while an app opens.
    fn start_bounce(&mut self, key: &ItemKey) {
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

/// Write the pinned items to `config.toml`, re-reading it first so settings another Lumen
/// process changed meanwhile are kept.
fn save_pins(pinned: &[String]) -> Result<()> {
    let mut config = Config::load_or_create()?;
    config.dock.pinned = pinned.to_vec();
    config.save()
}
