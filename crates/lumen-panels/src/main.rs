//! `lumen-panels` — Control Center and Notification Center. **Phase 3** (`plan.md`).
//!
//! One process, one window, drawn like the dock and menu bar (software renderer, `knowledge.md`
//! #36). It stays hidden until the menu bar posts `WM_APP + code`; it is light-dismissed by a
//! click outside it or Escape, with a timer that exists only while a panel is open.
//!
//! Reading Windows can be slow (radios, media sessions), so it happens on worker threads that
//! send finished snapshots back over a channel; the window never waits.

#![forbid(unsafe_code)]
#![windows_subsystem = "windows"]

mod control_center;
mod ui;

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::Instant;

use anyhow::Result;
use lumen_core::ipc::PANELS_WINDOW_CLASS;
use lumen_core::panels::{
    cc_hit, layout_control_center, slider_value, Box2, CcAction, CcElement, CcShape,
    ControlCenterModel, ListEntry, PanelKind, Section, SliderKind, Toggle, PANEL_RADIUS,
    PANEL_WIDTH,
};
use lumen_core::text::Fonts;
use lumen_core::{logging, Config};
use lumen_winapi::apps::{self, ComApartment};
use lumen_winapi::controls::{self, AppVolume, RadioWanted, Transport};
use lumen_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use lumen_winapi::monitor::{self, Monitor};
use lumen_winapi::{dpi, pointer, tray};
use tracing::{debug, info, warn};

/// Light-dismiss check while a panel is open.
const DISMISS_TIMER: usize = 2;
const DISMISS_MS: u32 = 60;
/// Refresh tick while a panel is open: cheap values every tick, the slow ones every 8th.
const REFRESH_TIMER: usize = 3;
const REFRESH_MS: u32 = 250;
/// Room around the panel for its shadow, in logical pixels.
const SHADOW: f32 = 16.0;
/// Height of the menu bar the panel hangs under, in logical pixels.
const BAR_HEIGHT: f32 = 26.0;

/// Everything one read of Windows produces for the Control Center.
struct Snapshot {
    model: ControlCenterModel,
    apps: Vec<AppVolume>,
}

/// Read Windows: radios, sound, brightness, media, and the list the open section needs.
fn gather(expanded: Option<Section>) -> Snapshot {
    let wifi = controls::radio_state(RadioWanted::Wifi);
    let volume = controls::volume_and_output();
    let mut model = ControlCenterModel {
        wifi,
        wifi_name: if wifi == Some(true) {
            controls::connected_network_name()
        } else {
            None
        },
        bluetooth: controls::radio_state(RadioWanted::Bluetooth),
        dark_mode: controls::dark_mode(),
        focus: controls::focus_on(),
        volume: volume.as_ref().map(|(l, m, _)| (*l, *m)),
        output_name: volume.map(|(_, _, n)| n),
        brightness: controls::brightness(),
        now_playing: controls::now_playing(),
        expanded,
        ..ControlCenterModel::default()
    };
    let mut apps = Vec::new();
    match expanded {
        Some(Section::Wifi) => {
            model.networks = controls::wifi_networks()
                .into_iter()
                .map(|(name, bars, secured, connected)| ListEntry {
                    title: name,
                    subtitle: format!(
                        "{}{} · {}/5",
                        if connected { "Connected · " } else { "" },
                        if secured { "Secured" } else { "Open" },
                        bars
                    ),
                    selected: connected,
                    level: None,
                })
                .collect();
        }
        Some(Section::Bluetooth) => {
            model.devices = controls::bluetooth_devices()
                .into_iter()
                .map(|name| ListEntry {
                    title: name,
                    subtitle: "Paired".into(),
                    selected: false,
                    level: None,
                })
                .collect();
        }
        Some(Section::Sound) => {
            model.outputs = controls::outputs()
                .into_iter()
                .map(|(_, name, default)| ListEntry {
                    title: name,
                    subtitle: String::new(),
                    selected: default,
                    level: None,
                })
                .collect();
            apps = controls::app_volumes();
            model.app_volumes = apps
                .iter()
                .map(|a| ListEntry {
                    title: a.name.clone(),
                    subtitle: String::new(),
                    selected: false,
                    level: Some(a.level),
                })
                .collect();
        }
        None => {}
    }
    Snapshot { model, apps }
}

/// A slider being dragged.
struct Drag {
    bounds: Box2,
    kind: SliderKind,
    last: f32,
}

struct Panels {
    window: LayeredWindow,
    monitor: Monitor,
    scale: f32,
    fonts: Fonts,
    open: Option<PanelKind>,
    model: ControlCenterModel,
    apps: Vec<AppVolume>,
    elements: Vec<CcElement>,
    /// Height of the panel body in logical pixels.
    height: f32,
    pixels: Vec<u8>,
    drag: Option<Drag>,
    tx: Sender<Snapshot>,
    rx: Receiver<Snapshot>,
    /// A read is running; do not start another.
    reading: bool,
    ticks: u32,
    opened_at: Instant,
}

impl Panels {
    fn new(window: LayeredWindow) -> Result<Self> {
        let (tx, rx) = channel();
        let monitor = monitor::choose(false)?;
        Ok(Self {
            window,
            scale: monitor.scale(),
            monitor,
            fonts: Fonts::load_system(),
            open: None,
            model: ControlCenterModel::default(),
            apps: Vec::new(),
            elements: Vec::new(),
            height: 100.0,
            pixels: Vec::new(),
            drag: None,
            tx,
            rx,
            reading: false,
            ticks: 0,
            opened_at: Instant::now(),
        })
    }

    /// Read Windows on a worker thread; the answer arrives on `rx`.
    fn start_read(&mut self) {
        if self.reading {
            return;
        }
        self.reading = true;
        let expanded = self.model.expanded;
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("lumen-panel-read".into())
            .spawn(move || {
                let _com = ComApartment::enter();
                let _ = tx.send(gather(expanded));
            });
        if spawned.is_err() {
            self.reading = false;
        }
    }

    /// Run `job` then read again, all off the window's thread (radios take a moment).
    fn run_then_read(&mut self, job: impl FnOnce() + Send + 'static) {
        let expanded = self.model.expanded;
        let tx = self.tx.clone();
        self.reading = true;
        let spawned = std::thread::Builder::new()
            .name("lumen-panel-act".into())
            .spawn(move || {
                let _com = ComApartment::enter();
                job();
                let _ = tx.send(gather(expanded));
            });
        if spawned.is_err() {
            self.reading = false;
        }
    }

    fn relayout(&mut self) {
        let (elements, height) = layout_control_center(&self.model);
        self.elements = elements;
        self.height = height;
    }

    fn open_panel(&mut self, kind: PanelKind) {
        if self.open == Some(kind) {
            self.close();
            return;
        }
        info!(?kind, "opening a panel");
        self.monitor = monitor::choose(false).unwrap_or(self.monitor);
        self.scale = self.monitor.scale();
        self.open = Some(kind);
        // The click that opened us is still "pressed since last check": consume it, and give
        // the pointer a moment before outside clicks count.
        let _ = (pointer::any_button_down(), pointer::escape_down());
        self.opened_at = Instant::now();
        // Cheap values first so the panel is not empty; the full read follows.
        self.model.dark_mode = controls::dark_mode();
        self.model.focus = controls::focus_on();
        self.model.expanded = None;
        self.relayout();
        self.window.set_visible(true);
        self.render();
        self.window.set_timer(DISMISS_TIMER, DISMISS_MS);
        self.window.set_timer(REFRESH_TIMER, REFRESH_MS);
        self.ticks = 0;
        self.start_read();
    }

    fn close(&mut self) {
        if self.open.take().is_none() {
            return;
        }
        debug!("panel closed");
        self.drag = None;
        self.window.kill_timer(DISMISS_TIMER);
        self.window.kill_timer(REFRESH_TIMER);
        self.window.set_visible(false);
    }

    /// Window size and position in physical pixels, and the body's offset inside the window.
    fn frame(&self) -> (i32, i32, u32, u32) {
        let s = self.scale;
        let w = ((PANEL_WIDTH + 2.0 * SHADOW) * s).ceil() as u32;
        let h = ((self.height + 2.0 * SHADOW) * s).ceil() as u32;
        let right = self.monitor.rect.right - (8.0 * s) as i32;
        let x = right - (PANEL_WIDTH * s) as i32 - (SHADOW * s) as i32;
        let y = self.monitor.rect.top + ((BAR_HEIGHT + 4.0 - SHADOW) * s) as i32;
        (x, y, w, h)
    }

    fn render(&mut self) {
        if self.open.is_none() {
            return;
        }
        let (x, y, w, h) = self.frame();
        let Some(mut pm) = tiny_skia::Pixmap::new(w, h) else {
            return;
        };
        let s = self.scale;
        let body = Box2::new(SHADOW * s, SHADOW * s, PANEL_WIDTH * s, self.height * s);
        ui::panel_body(&mut pm, body, PANEL_RADIUS, s);
        let size_px = 13.0 * s;
        control_center::draw(
            &mut pm,
            &mut self.fonts,
            &self.elements,
            s,
            (SHADOW * s, SHADOW * s),
            size_px,
        );
        self.pixels.clear();
        self.pixels.extend_from_slice(pm.data());
        for px in self.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        if let Err(err) = self.window.present(x, y, w as i32, h as i32, &self.pixels) {
            warn!(error = %err, "could not present the panel");
        }
    }

    /// Client pixels to panel-body logical coordinates.
    fn to_panel(&self, x: i32, y: i32) -> (f32, f32) {
        (
            x as f32 / self.scale - SHADOW,
            y as f32 / self.scale - SHADOW,
        )
    }

    fn slider_at(&self, px: f32, py: f32) -> Option<(Box2, SliderKind)> {
        self.elements.iter().rev().find_map(|e| match &e.shape {
            CcShape::Slider { kind, .. } if e.bounds.contains(px, py) => Some((e.bounds, *kind)),
            _ => None,
        })
    }

    fn pointer_down(&mut self, x: i32, y: i32) {
        let (px, py) = self.to_panel(x, y);
        // A press on the mute speaker is a click, not a drag.
        if matches!(cc_hit(&self.elements, px, py), Some(CcAction::ToggleMute)) {
            return;
        }
        if let Some((bounds, kind)) = self.slider_at(px, py) {
            self.drag = Some(Drag {
                bounds,
                kind,
                last: -1.0,
            });
            self.drag_to(x);
        }
    }

    fn pointer_moved(&mut self, x: i32) {
        if self.drag.is_some() {
            self.drag_to(x);
        }
    }

    /// Follow the pointer along the dragged slider and apply the value.
    fn drag_to(&mut self, x: i32) {
        let Some(d) = self.drag.as_mut() else { return };
        let value = slider_value(d.bounds, x as f32 / self.scale - SHADOW);
        if (value - d.last).abs() < 0.01 {
            return;
        }
        d.last = value;
        let kind = d.kind;
        match kind {
            SliderKind::Volume => {
                controls::set_volume(value);
                if let Some(v) = self.model.volume.as_mut() {
                    *v = (value, false);
                }
            }
            SliderKind::Brightness => {
                controls::set_brightness(value);
                self.model.brightness = Some(value);
            }
            SliderKind::App(i) => {
                if let Some(app) = self.apps.get(i) {
                    controls::set_app_volume(app.pid, value);
                }
                if let Some(e) = self.model.app_volumes.get_mut(i) {
                    e.level = Some(value);
                }
            }
        }
        self.relayout();
        self.render();
    }

    fn clicked(&mut self, x: i32, y: i32) {
        if self.drag.take().is_some() {
            return; // the release that ends a drag
        }
        let (px, py) = self.to_panel(x, y);
        if px < 0.0 || py < 0.0 || px >= PANEL_WIDTH || py >= self.height {
            return;
        }
        let Some(action) = cc_hit(&self.elements, px, py) else {
            return;
        };
        debug!(?action, "panel action");
        self.perform(action);
    }

    fn perform(&mut self, action: CcAction) {
        match action {
            CcAction::Toggle(Toggle::DarkMode) => {
                let dark = !self.model.dark_mode;
                if let Err(err) = controls::set_dark_mode(dark) {
                    warn!(error = %err, "could not change the appearance");
                }
                self.model.dark_mode = controls::dark_mode();
            }
            CcAction::Toggle(Toggle::Focus) => {
                let on = !self.model.focus;
                if let Err(err) = controls::set_focus(on) {
                    warn!(error = %err, "could not change Focus");
                }
                self.model.focus = controls::focus_on();
            }
            CcAction::Toggle(t @ (Toggle::Wifi | Toggle::Bluetooth)) => {
                let (wanted, on) = match t {
                    Toggle::Wifi => (RadioWanted::Wifi, self.model.wifi),
                    _ => (RadioWanted::Bluetooth, self.model.bluetooth),
                };
                let target = !on.unwrap_or(false);
                // Show the new state at once; the read that follows the change corrects it.
                match t {
                    Toggle::Wifi => self.model.wifi = Some(target),
                    _ => self.model.bluetooth = Some(target),
                }
                self.run_then_read(move || {
                    if !controls::set_radio(wanted, target) {
                        tracing::warn!(?wanted, "Windows did not change the radio");
                    }
                });
            }
            CcAction::Expand(section) => {
                self.model.expanded = if self.model.expanded == Some(section) {
                    None
                } else {
                    Some(section)
                };
                self.start_read();
            }
            CcAction::ToggleMute => {
                if let Some((level, muted)) = self.model.volume {
                    controls::set_mute(!muted);
                    self.model.volume = Some((level, !muted));
                }
            }
            CcAction::PlayPause | CcAction::Previous | CcAction::Next => {
                let command = match action {
                    CcAction::Previous => Transport::Previous,
                    CcAction::Next => Transport::Next,
                    _ => Transport::PlayPause,
                };
                self.run_then_read(move || {
                    controls::transport(command);
                });
            }
            CcAction::PickOutput(_) => {
                // Switching the default device needs an undocumented interface; Windows' own
                // page does it (knowledge.md #36).
                apps::shell_open_detached("ms-settings:sound".to_string());
                self.close();
                return;
            }
            CcAction::OpenSettings(uri) => {
                apps::shell_open_detached(uri.to_string());
                self.close();
                return;
            }
            CcAction::SetVolume(_) | CcAction::SetBrightness(_) | CcAction::SetAppVolume { .. } => {
            }
        }
        self.relayout();
        self.render();
    }

    fn apply(&mut self, snap: Snapshot) {
        self.reading = false;
        if self.open.is_none() {
            return;
        }
        // Do not fight a slider the user is holding.
        let keep = self.drag.is_some();
        let volume = self.model.volume;
        self.model = snap.model;
        self.apps = snap.apps;
        if keep {
            self.model.volume = volume;
        }
        self.relayout();
        self.render();
    }

    /// Light-dismiss: Escape, or a button pressed outside the panel body.
    fn check_dismiss(&mut self) {
        if self.open.is_none() {
            self.window.kill_timer(DISMISS_TIMER);
            return;
        }
        if self.opened_at.elapsed() < std::time::Duration::from_millis(300) {
            return;
        }
        let (x, y, _, _) = self.frame();
        let s = self.scale;
        let outside = pointer::any_button_down()
            && pointer::cursor().is_some_and(|(cx, cy)| {
                let (bx, by) = (x as f32 + SHADOW * s, y as f32 + SHADOW * s);
                !((cx as f32) >= bx
                    && (cx as f32) < bx + PANEL_WIDTH * s
                    && (cy as f32) >= by
                    && (cy as f32) < by + self.height * s)
            })
            && self.drag.is_none();
        if pointer::escape_down() || outside {
            self.close();
        }
    }

    fn tick(&mut self) {
        if self.open.is_none() {
            return;
        }
        while let Ok(snap) = self.rx.try_recv() {
            self.apply(snap);
        }
        self.ticks += 1;
        // Within a quarter second Windows' own UI and ours agree on the cheap values.
        let (dark, focus) = (controls::dark_mode(), controls::focus_on());
        let mut changed = dark != self.model.dark_mode || focus != self.model.focus;
        self.model.dark_mode = dark;
        self.model.focus = focus;
        if self.drag.is_none() {
            if let Some((level, muted, _)) = controls::volume_and_output() {
                if self.model.volume != Some((level, muted)) {
                    self.model.volume = Some((level, muted));
                    changed = true;
                }
            }
        }
        if self.ticks % 8 == 0 {
            self.start_read();
        }
        if changed {
            self.relayout();
            self.render();
        }
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("panels")?;
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in lumen-panels");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;
    let _config = Config::load_or_create()?;
    let window = LayeredWindow::create(PANELS_WINDOW_CLASS, "Lumen Panels")?;
    let mut panels = Panels::new(window)?;
    panels.window.set_visible(false);
    info!("panels ready");

    let started = Instant::now();
    'run: while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::AppMessage(code) => {
                    if let Some(kind) = PanelKind::from_code(code) {
                        match kind {
                            PanelKind::ControlCenter => panels.open_panel(kind),
                            PanelKind::NotificationCenter => {
                                debug!("notification center is not built yet")
                            }
                        }
                    }
                }
                SurfaceEvent::Timer(DISMISS_TIMER) => panels.check_dismiss(),
                SurfaceEvent::Timer(REFRESH_TIMER) => panels.tick(),
                SurfaceEvent::PointerDown { x, y } => panels.pointer_down(x, y),
                SurfaceEvent::PointerMove { x, .. } => panels.pointer_moved(x),
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Left,
                } => panels.clicked(x, y),
                SurfaceEvent::CaptureLost => panels.drag = None,
                SurfaceEvent::DpiChanged(_) | SurfaceEvent::DisplayChanged => {
                    if panels.open.is_some() {
                        panels.close();
                    }
                }
                SurfaceEvent::CloseRequested => {
                    info!(uptime_s = started.elapsed().as_secs(), "close requested");
                    break 'run;
                }
                _ => {}
            }
        }
    }
    info!("panels exited cleanly");
    Ok(())
}
