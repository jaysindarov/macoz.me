//! `macoz-panels` — Control Center and Notification Center. **Phase 3** (`plan.md`).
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
mod notification_center;
use macoz_ui as ui;
mod widgets;

use std::sync::mpsc::{channel, Receiver, Sender};
use std::time::{Duration, Instant};

use anyhow::Result;
use macoz_core::ipc::PANELS_WINDOW_CLASS;
use macoz_core::notifications::{
    counts_by_app, layout_notifications, nc_hit, Access, NcAction, NcElement, NcModel, NC_WIDTH,
};
use macoz_core::panels::{
    cc_hit, layout_control_center, slider_value, Box2, CcAction, CcElement, CcShape,
    ControlCenterModel, ListEntry, PanelKind, Section, SliderKind, Toggle, PANEL_RADIUS,
    PANEL_WIDTH,
};
use macoz_core::text::Fonts;
use macoz_core::weather::{forecast_url, parse_open_meteo};
use macoz_core::widgets::{
    drop_index, edit_hit, pack, Placed, WidgetAction, WidgetKind, WidgetLayout,
};
use macoz_core::{logging, Config};
use macoz_winapi::apps::{self, ComApartment};
use macoz_winapi::controls::{self, AppVolume, RadioWanted, Transport};
use macoz_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use macoz_winapi::monitor::{self, Monitor};
use macoz_winapi::{clock_power, dpi, notifications, pointer, tray};
use tracing::{debug, info, warn};

/// Light-dismiss check while a panel is open.
const DISMISS_TIMER: usize = 2;
const DISMISS_MS: u32 = 60;
/// Refresh tick while a panel is open: cheap values every tick, the slow ones every 8th.
const REFRESH_TIMER: usize = 3;
const REFRESH_MS: u32 = 250;
/// Re-reads notifications so the dock's badges stay current while no panel is open.
const BADGE_TIMER: usize = 4;
const BADGE_MS: u32 = 5_000;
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

/// What a worker thread sends back.
enum Update {
    Widgets(Box<WidgetUpdate>),
    Cc(Box<Snapshot>),
    Nc {
        access: Access,
        list: Vec<macoz_core::notifications::Notification>,
    },
}

/// Read notification access and, when allowed, the list. Also refreshes the dock's badges.
fn gather_notifications() -> Update {
    let access = notifications::access();
    let list = if access == Access::Allowed {
        notifications::list()
    } else {
        Vec::new()
    };
    if access == Access::Allowed {
        if let Err(err) = notifications::write_badges(&counts_by_app(&list)) {
            tracing::debug!(error = %err, "could not write the badge file");
        }
    }
    Update::Nc { access, list }
}

/// What to refresh for the widgets, decided on the window's thread and done on a worker.
#[derive(Default)]
struct WidgetJob {
    peripherals: bool,
    now_playing: bool,
    /// Fetch the forecast for these coordinates (`celsius` last); ask Windows for them first
    /// when `locate` is set.
    weather: Option<(f64, f64, bool)>,
    locate: bool,
    photo: Option<(std::path::PathBuf, u64)>,
}

impl WidgetJob {
    fn is_empty(&self) -> bool {
        !self.peripherals
            && !self.now_playing
            && self.weather.is_none()
            && !self.locate
            && self.photo.is_none()
    }
}

#[derive(Default)]
struct WidgetUpdate {
    peripherals: Option<Vec<(String, Option<u8>)>>,
    now_playing: Option<Option<macoz_core::panels::NowPlaying>>,
    weather: Option<widgets::WeatherState>,
    location: Option<Option<(f64, f64)>>,
    photo: Option<(Option<widgets::Photo>, bool)>,
}

fn run_widget_job(job: WidgetJob) -> WidgetUpdate {
    let mut out = WidgetUpdate::default();
    if job.peripherals {
        out.peripherals = Some(controls::peripheral_batteries());
    }
    if job.now_playing {
        out.now_playing = Some(controls::now_playing());
    }
    let mut weather = job.weather;
    if job.locate {
        let at = controls::coarse_location();
        out.location = Some(at);
        weather = at.map(|(lat, lon)| (lat, lon, weather.map_or(true, |w| w.2)));
        if at.is_none() {
            out.weather = Some(widgets::WeatherState::Unavailable);
        }
    }
    if let Some((lat, lon, celsius)) = weather {
        // Only the coordinates, rounded to 0.1 degrees, leave the PC (knowledge.md #38).
        out.weather = Some(
            controls::http_get(&forecast_url(lat, lon, celsius))
                .and_then(|json| parse_open_meteo(&json, 8))
                .map_or(
                    widgets::WeatherState::Unavailable,
                    widgets::WeatherState::Ready,
                ),
        );
    }
    if let Some((folder, seconds)) = job.photo {
        out.photo = Some(match widgets::load_photo(&folder, seconds) {
            Ok(Some(photo)) => (Some(photo), false),
            Ok(None) | Err(_) => (None, true),
        });
    }
    out
}

fn layout_file() -> Option<std::path::PathBuf> {
    macoz_core::paths::data_dir()
        .ok()
        .map(|d| d.join("widgets.json"))
}

fn load_layout() -> WidgetLayout {
    layout_file()
        .and_then(|p| std::fs::read_to_string(p).ok())
        .map(|t| WidgetLayout::parse(&t))
        .unwrap_or_default()
}

fn now_unix() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs() as i64)
}

/// A slider being dragged.
struct Drag {
    bounds: Box2,
    kind: SliderKind,
    last: f32,
}

/// A widget being dragged in Edit mode.
struct WidgetDrag {
    index: usize,
    start: (f32, f32),
    moved: bool,
    over: Option<usize>,
}

/// Something the keyboard can land on.
#[derive(Clone, Debug)]
enum Target {
    Cc(CcAction, SliderKind2),
    Nc(NcAction),
    Edit,
    Remove(usize),
    Cycle(usize),
    Add(WidgetKind),
    Press(usize),
}

/// The slider a Control Center target is, if it is one (arrow keys move it).
type SliderKind2 = Option<SliderKind>;

/// Distance the pointer must travel before a press on a widget becomes a drag.
const DRAG_SLOP: f32 = 6.0;
/// Pixels one wheel notch scrolls.
const SCROLL_STEP: f32 = 48.0;
const WIDGET_HEADER: f32 = 28.0;

struct Panels {
    window: LayeredWindow,
    monitor: Monitor,
    /// The panel window is on screen (so a new backdrop picture must hide it first).
    window_shown: bool,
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
    tx: Sender<Update>,
    rx: Receiver<Update>,
    nc: NcModel,
    nc_elements: Vec<NcElement>,
    /// A read is running; do not start another.
    reading: bool,
    ticks: u32,
    opened_at: Instant,
    layout: WidgetLayout,
    editing: bool,
    wdata: widgets::WidgetData,
    widget_reading: bool,
    placed: Vec<Placed>,
    chips: Vec<(WidgetKind, Box2)>,
    /// Top of the widget canvas in panel coordinates (before scrolling).
    canvas_top: f32,
    header: Box2,
    /// Full height of the Notification Center's content, and how far it is scrolled.
    content_height: f32,
    scroll: f32,
    widget_drag: Option<WidgetDrag>,
    last_periph: Option<Instant>,
    last_weather: Option<Instant>,
    last_photo_slot: Option<u64>,
    /// Added to the clock when picking a picture, so a press shows the next one.
    photo_bump: u64,
    last_minute: u8,
    /// Keyboard focus: an index into `targets()`. `None` until the user presses Tab or an arrow.
    focus: Option<usize>,
}

impl Panels {
    fn new(window: LayeredWindow) -> Result<Self> {
        let (tx, rx) = channel();
        let monitor = monitor::choose(false)?;
        Ok(Self {
            window,
            scale: monitor.scale(),
            monitor,
            window_shown: false,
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
            nc: NcModel::default(),
            nc_elements: Vec::new(),
            reading: false,
            ticks: 0,
            opened_at: Instant::now(),
            layout: load_layout(),
            editing: false,
            wdata: widgets::WidgetData::default(),
            widget_reading: false,
            placed: Vec::new(),
            chips: Vec::new(),
            canvas_top: 0.0,
            header: Box2::new(0.0, 0.0, 0.0, 0.0),
            content_height: 0.0,
            scroll: 0.0,
            widget_drag: None,
            last_periph: None,
            last_weather: None,
            last_photo_slot: None,
            photo_bump: 0,
            last_minute: 99,
            focus: None,
        })
    }

    /// Read Windows on a worker thread; the answer arrives on `rx`.
    fn start_read(&mut self) {
        if self.reading {
            return;
        }
        self.reading = true;
        let expanded = self.model.expanded;
        let notification_center = self.open == Some(PanelKind::NotificationCenter);
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("macoz-panel-read".into())
            .spawn(move || {
                let _com = ComApartment::enter();
                let _ = tx.send(if notification_center {
                    gather_notifications()
                } else {
                    Update::Cc(Box::new(gather(expanded)))
                });
            });
        if spawned.is_err() {
            self.reading = false;
        }
    }

    /// Run `job` then read again, all off the window's thread (radios, dismissals take a moment).
    fn run_then_read(&mut self, job: impl FnOnce() + Send + 'static) {
        let expanded = self.model.expanded;
        let notification_center = self.open == Some(PanelKind::NotificationCenter);
        let tx = self.tx.clone();
        self.reading = true;
        let spawned = std::thread::Builder::new()
            .name("macoz-panel-act".into())
            .spawn(move || {
                let _com = ComApartment::enter();
                job();
                let _ = tx.send(if notification_center {
                    gather_notifications()
                } else {
                    Update::Cc(Box::new(gather(expanded)))
                });
            });
        if spawned.is_err() {
            self.reading = false;
        }
    }

    fn relayout(&mut self) {
        match self.open {
            Some(PanelKind::NotificationCenter) => {
                let pad = macoz_core::panels::PANEL_PADDING;
                let (elements, end) = layout_notifications(&self.nc, now_unix(), pad);
                self.nc_elements = elements;
                let canvas_w = NC_WIDTH - 2.0 * pad;
                self.header = Box2::new(pad, end + 14.0, canvas_w, WIDGET_HEADER);
                self.canvas_top = self.header.bottom() + 8.0;
                let (placed, canvas_h) = pack(&self.layout.widgets, canvas_w);
                self.placed = placed;
                let bottom = if self.editing {
                    let (chips, bottom) = widgets::chips_for(&self.layout, canvas_h, canvas_w);
                    self.chips = chips;
                    bottom
                } else {
                    self.chips.clear();
                    canvas_h
                };
                self.content_height = self.canvas_top + bottom + pad;
                // The panel grows to its content and then stops at the screen's edge; past
                // that it scrolls.
                let room = (self.monitor.rect.bottom - self.monitor.rect.top) as f32 / self.scale
                    - BAR_HEIGHT
                    - 24.0;
                self.height = self.content_height.min(room.max(200.0));
                self.scroll = self
                    .scroll
                    .clamp(0.0, (self.content_height - self.height).max(0.0));
            }
            _ => {
                let (elements, height) = layout_control_center(&self.model);
                self.elements = elements;
                self.height = height;
            }
        }
    }

    fn width(&self) -> f32 {
        match self.open {
            Some(PanelKind::NotificationCenter) => NC_WIDTH,
            _ => PANEL_WIDTH,
        }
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
        self.focus = None;
        // Cheap values first so the panel is not empty; the full read follows.
        self.model.dark_mode = controls::dark_mode();
        self.model.focus = controls::focus_on();
        self.nc.focus = self.model.focus;
        if kind == PanelKind::ControlCenter {
            self.model.expanded = None;
        } else {
            // Re-read the layout so an edit made outside (or by an earlier run) is honoured.
            self.layout = load_layout();
            self.editing = false;
            self.scroll = 0.0;
            self.wdata.laptop = clock_power::battery();
        }
        self.relayout();
        self.take_backdrop();
        self.window.set_visible(true);
        self.render();
        self.window.set_timer(DISMISS_TIMER, DISMISS_MS);
        self.window.set_timer(REFRESH_TIMER, REFRESH_MS);
        self.ticks = 0;
        self.start_read();
    }

    /// Picture what is behind the panel for its frosted glass, while the panel is hidden.
    fn take_backdrop(&mut self) {
        if self.window_shown {
            // Switching panels: get ours out of the picture first.
            self.window.set_visible(false);
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        let r = self.monitor.rect;
        let pic = macoz_winapi::capture::screen(
            r,
            (r.width() / 4).max(1) as u32,
            (r.height() / 4).max(1) as u32,
        );
        ui::glass::set_backdrop(pic.and_then(|p| {
            ui::glass::Backdrop::from_capture(&p.rgba, p.width, p.height, r.left, r.top, r.width())
        }));
        self.window_shown = true;
    }

    fn close(&mut self) {
        self.window_shown = false;
        if self.open.take().is_none() {
            return;
        }
        debug!("panel closed");
        self.drag = None;
        self.widget_drag = None;
        self.editing = false;
        self.window.kill_timer(DISMISS_TIMER);
        self.window.kill_timer(REFRESH_TIMER);
        self.window.set_visible(false);
    }

    /// Window size and position in physical pixels, and the body's offset inside the window.
    fn frame(&self) -> (i32, i32, u32, u32) {
        let s = self.scale;
        let w = ((self.width() + 2.0 * SHADOW) * s).ceil() as u32;
        let h = ((self.height + 2.0 * SHADOW) * s).ceil() as u32;
        let right = self.monitor.rect.right - (8.0 * s) as i32;
        let x = right - (self.width() * s) as i32 - (SHADOW * s) as i32;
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
        let body = Box2::new(SHADOW * s, SHADOW * s, self.width() * s, self.height * s);
        ui::glass::set_surface_origin(x, y);
        let floating =
            self.open == Some(PanelKind::NotificationCenter) && ui::glass::has_backdrop();
        if floating {
            // Notification Center has no panel of its own: its cards float on the desktop.
            // A barely-there fill keeps the gaps between them clickable and scrollable.
            ui::fill_round(
                &mut pm,
                Box2::new(body.x / s, body.y / s, body.w / s, body.h / s),
                PANEL_RADIUS,
                (0, 0, 0, 2),
                s,
            );
        } else {
            ui::panel_body(&mut pm, body, PANEL_RADIUS, s);
        }
        let size_px = 13.0 * s;
        match self.open {
            Some(PanelKind::NotificationCenter) => {
                // The content is drawn into its own pixmap placed `SHADOW` in from the window.
                let o = (SHADOW * s) as i32;
                ui::glass::set_surface_origin(x + o, y + o);
                self.draw_nc(&mut pm, size_px);
                ui::glass::set_surface_origin(x, y);
            }
            _ => control_center::draw(
                &mut pm,
                &mut self.fonts,
                &self.elements,
                s,
                (SHADOW * s, SHADOW * s),
                size_px,
            ),
        }
        if self.open == Some(PanelKind::ControlCenter) {
            self.draw_focus(&mut pm, (SHADOW * s, SHADOW * s));
        }
        self.pixels.clear();
        self.pixels.extend_from_slice(pm.data());
        for px in self.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        if let Err(err) = self.window.present(x, y, w as i32, h as i32, &self.pixels) {
            warn!(error = %err, "could not present the panel");
        }
    }

    /// The Notification Center: notifications, then the widget canvas, scrolled together and
    /// clipped to the panel's rounded body.
    fn draw_nc(&mut self, pm: &mut tiny_skia::Pixmap, size_px: f32) {
        let s = self.scale;
        let (bw, bh) = (
            (self.width() * s).ceil() as u32,
            (self.height * s).ceil() as u32,
        );
        let Some(mut content) = tiny_skia::Pixmap::new(bw, bh) else {
            return;
        };
        notification_center::draw(
            &mut content,
            &mut self.fonts,
            &self.nc_elements,
            s,
            (0.0, -self.scroll * s),
            size_px,
        );
        // "Edit Widgets" (or "Done"): a small glass pill centred above the widgets, as on macOS.
        let pill = self.edit_pill();
        let pill = Box2::new(pill.x, pill.y - self.scroll, pill.w, pill.h);
        if self.editing {
            ui::fill_round(&mut content, pill, 13.0, ui::TILE_ON, s);
        } else {
            ui::glass::glass(&mut content, pill, 13.0, ui::glass::TINT_CARD, s);
        }
        let label = if self.editing { "Done" } else { "Edit Widgets" };
        let lw = self.fonts.measure(label, size_px * 0.95);
        ui::text(
            &mut content,
            &mut self.fonts,
            label,
            (pill.x + pill.w / 2.0) * s - lw / 2.0,
            (pill.y + pill.h / 2.0) * s,
            size_px * 0.95,
            235,
            pill.w * s,
        );
        let scene = widgets::Scene {
            layout: &self.layout,
            placed: &self.placed,
            data: &self.wdata,
            now: clock_power::local_now(),
            first_weekday: clock_power::first_weekday(),
            editing: self.editing,
            dragging: self
                .widget_drag
                .as_ref()
                .filter(|d| d.moved)
                .map(|d| (d.index, d.over)),
            origin: (
                macoz_core::panels::PANEL_PADDING,
                self.canvas_top - self.scroll,
            ),
            scale: s,
            size_px,
            chips: &self.chips,
        };
        widgets::draw_widgets(&mut content, &mut self.fonts, &scene);
        self.draw_focus(&mut content, (0.0, -self.scroll * s));
        if self.content_height > self.height {
            // A thin scroll indicator on the right edge.
            let track = self.height - 16.0;
            let thumb = (track * self.height / self.content_height).max(24.0);
            let top =
                8.0 + (track - thumb) * self.scroll / (self.content_height - self.height).max(1.0);
            ui::fill_round(
                &mut content,
                Box2::new(self.width() - 6.0, top, 3.0, thumb),
                1.5,
                (255, 255, 255, 70),
                s,
            );
        }
        let origin = (SHADOW * s) as i32;
        let mut mask = tiny_skia::Mask::new(pm.width(), pm.height());
        if let (Some(mask), Some(path)) = (
            mask.as_mut(),
            ui::rounded(
                SHADOW * s,
                SHADOW * s,
                bw as f32,
                bh as f32,
                PANEL_RADIUS * s,
            ),
        ) {
            mask.fill_path(
                &path,
                tiny_skia::FillRule::Winding,
                true,
                tiny_skia::Transform::identity(),
            );
        }
        pm.draw_pixmap(
            origin,
            origin,
            content.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            mask.as_ref(),
        );
    }

    /// Everything the keyboard can reach, in reading order, with its box in panel coordinates
    /// (before scrolling).
    fn targets(&self) -> Vec<(Box2, Target)> {
        let mut out = Vec::new();
        match self.open {
            Some(PanelKind::ControlCenter) => {
                for e in &self.elements {
                    if let Some(a) = e.action.clone() {
                        let slider = match &e.shape {
                            CcShape::Slider { kind, .. } => Some(*kind),
                            _ => None,
                        };
                        let a = if matches!(slider, Some(SliderKind::Volume)) {
                            CcAction::ToggleMute
                        } else {
                            a
                        };
                        out.push((e.bounds, Target::Cc(a, slider)));
                    }
                }
            }
            Some(PanelKind::NotificationCenter) => {
                for e in &self.nc_elements {
                    if let Some(a) = e.action.clone() {
                        out.push((e.bounds, Target::Nc(a)));
                    }
                }
                out.push((self.edit_pill(), Target::Edit));
                let pad = macoz_core::panels::PANEL_PADDING;
                let at = |b: Box2| Box2::new(b.x + pad, b.y + self.canvas_top, b.w, b.h);
                for p in &self.placed {
                    let b = at(p.bounds);
                    if self.editing {
                        out.push((
                            Box2::new(b.x + 4.0, b.y + 4.0, 24.0, 24.0),
                            Target::Remove(p.index),
                        ));
                        out.push((
                            Box2::new(b.x + b.w - 28.0, b.y + 4.0, 24.0, 24.0),
                            Target::Cycle(p.index),
                        ));
                    } else {
                        out.push((b, Target::Press(p.index)));
                    }
                }
                for (kind, c) in &self.chips {
                    out.push((at(*c), Target::Add(*kind)));
                }
            }
            None => {}
        }
        out
    }

    /// Keys, polled with the dismiss timer (the panel never has keyboard focus, so Windows
    /// does not send them to it). Nothing happens until Tab or an arrow engages the panel.
    fn keyboard(&mut self) {
        use pointer::{key_pressed, Key};
        let (tab, up, down, left, right, enter, space) = (
            key_pressed(Key::Tab),
            key_pressed(Key::Up),
            key_pressed(Key::Down),
            key_pressed(Key::Left),
            key_pressed(Key::Right),
            key_pressed(Key::Enter),
            key_pressed(Key::Space),
        );
        let targets = self.targets();
        if targets.is_empty() {
            return;
        }
        let backwards = up || (tab && pointer::shift_down());
        let forwards = down || (tab && !backwards);
        let Some(current) = self.focus else {
            if forwards || backwards {
                self.focus = Some(if backwards { targets.len() - 1 } else { 0 });
                self.focus_changed(&targets);
            }
            return;
        };
        let current = current.min(targets.len() - 1);
        if forwards {
            self.focus = Some((current + 1) % targets.len());
            self.focus_changed(&targets);
        } else if backwards {
            self.focus = Some((current + targets.len() - 1) % targets.len());
            self.focus_changed(&targets);
        } else if left || right {
            if let Target::Cc(_, Some(kind)) = &targets[current].1 {
                self.nudge_slider(*kind, if right { 0.05 } else { -0.05 });
            }
        } else if enter || space {
            self.activate(targets[current].1.clone());
        }
    }

    /// Bring the focused target into view and redraw.
    fn focus_changed(&mut self, targets: &[(Box2, Target)]) {
        if let (Some(i), Some(PanelKind::NotificationCenter)) = (self.focus, self.open) {
            if let Some((b, _)) = targets.get(i) {
                let max = (self.content_height - self.height).max(0.0);
                if b.y < self.scroll + 8.0 {
                    self.scroll = (b.y - 8.0).clamp(0.0, max);
                } else if b.bottom() > self.scroll + self.height - 8.0 {
                    self.scroll = (b.bottom() - self.height + 8.0).clamp(0.0, max);
                }
            }
        }
        self.render();
    }

    fn nudge_slider(&mut self, kind: SliderKind, delta: f32) {
        let current = match kind {
            SliderKind::Volume => self.model.volume.map(|v| v.0),
            SliderKind::Brightness => self.model.brightness,
            SliderKind::App(i) => self.model.app_volumes.get(i).and_then(|e| e.level),
        };
        let Some(value) = current.map(|v| (v + delta).clamp(0.0, 1.0)) else {
            return;
        };
        match kind {
            SliderKind::Volume => {
                controls::set_volume(value);
                self.model.volume = Some((value, false));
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

    /// Enter or Space on the focused target.
    fn activate(&mut self, target: Target) {
        match target {
            Target::Cc(action, _) => self.perform(action),
            Target::Nc(action) => self.perform_nc(action),
            Target::Edit => {
                self.editing = !self.editing;
                self.relayout();
                self.render();
            }
            Target::Remove(i) => {
                self.layout.remove(i);
                self.save_layout();
                self.relayout();
                self.render();
            }
            Target::Cycle(i) => {
                self.layout.cycle_size(i);
                self.save_layout();
                self.relayout();
                self.render();
            }
            Target::Add(kind) => {
                self.layout.add(kind);
                self.save_layout();
                self.relayout();
                self.render();
            }
            Target::Press(i) => {
                if let Some(p) = self.placed.iter().find(|p| p.index == i).copied() {
                    self.widget_press(i, p.bounds.w / 2.0, p.bounds.h - 30.0);
                    self.relayout();
                    self.render();
                }
            }
        }
    }

    /// Outline the focused target (physical pixels; `shift` is the body's offset and the scroll
    /// already applied).
    fn draw_focus(&self, pm: &mut tiny_skia::Pixmap, shift: (f32, f32)) {
        let Some(i) = self.focus else { return };
        let targets = self.targets();
        let Some((b, _)) = targets.get(i.min(targets.len().saturating_sub(1))) else {
            return;
        };
        let s = self.scale;
        if let Some(p) = ui::rounded(
            (b.x - 2.0) * s + shift.0,
            (b.y - 2.0) * s + shift.1,
            (b.w + 4.0) * s,
            (b.h + 4.0) * s,
            14.0 * s,
        ) {
            pm.stroke_path(
                &p,
                &ui::paint((255, 255, 255, 235)),
                &ui::stroke(2.0 * s),
                tiny_skia::Transform::identity(),
                None,
            );
        }
    }

    fn save_layout(&self) {
        let Some(path) = layout_file() else { return };
        let tmp = path.with_extension("json.tmp");
        if let Err(err) =
            std::fs::write(&tmp, self.layout.to_json()).and_then(|_| std::fs::rename(&tmp, &path))
        {
            warn!(error = %err, "could not save the widget layout");
        }
    }

    fn has_widget(&self, kind: WidgetKind) -> bool {
        self.layout.widgets.iter().any(|w| w.kind == kind)
    }

    /// Decide what the widgets need refreshed and start one worker for it.
    fn schedule_widgets(&mut self) {
        if self.open != Some(PanelKind::NotificationCenter) || self.widget_reading {
            return;
        }
        let stale = |t: Option<Instant>, limit: Duration| t.map_or(true, |t| t.elapsed() > limit);
        let mut job = WidgetJob::default();
        if self.has_widget(WidgetKind::Battery) && stale(self.last_periph, Duration::from_secs(60))
        {
            job.peripherals = true;
            self.last_periph = Some(Instant::now());
        }
        if self.has_widget(WidgetKind::NowPlaying) && self.ticks % 16 == 1 {
            job.now_playing = true;
        }
        if self.has_widget(WidgetKind::Weather) {
            let st = self.layout.settings.clone();
            if !st.weather_enabled {
                self.wdata.weather = widgets::WeatherState::Off;
            } else if stale(self.last_weather, Duration::from_secs(15 * 60)) {
                job.weather = Some((st.latitude, st.longitude, st.celsius));
                job.locate = st.latitude == 0.0 && st.longitude == 0.0;
                self.last_weather = Some(Instant::now());
                if !matches!(self.wdata.weather, widgets::WeatherState::Ready(_)) {
                    self.wdata.weather = widgets::WeatherState::Loading;
                }
            }
        }
        if self.has_widget(WidgetKind::Photos) {
            let slot = now_unix() as u64 / widgets::PHOTO_PERIOD + self.photo_bump;
            if self.last_photo_slot != Some(slot) {
                self.last_photo_slot = Some(slot);
                job.photo = Some((
                    widgets::photos_folder(&self.layout.settings.photos_folder),
                    slot * widgets::PHOTO_PERIOD,
                ));
            }
        }
        if job.is_empty() {
            return;
        }
        self.widget_reading = true;
        let tx = self.tx.clone();
        let spawned = std::thread::Builder::new()
            .name("macoz-widgets".into())
            .spawn(move || {
                let _com = ComApartment::enter();
                let _ = tx.send(Update::Widgets(Box::new(run_widget_job(job))));
            });
        if spawned.is_err() {
            self.widget_reading = false;
        }
    }

    fn apply_widgets(&mut self, u: WidgetUpdate) {
        self.widget_reading = false;
        if let Some(p) = u.peripherals {
            self.wdata.peripherals = p;
        }
        if let Some(n) = u.now_playing {
            self.wdata.now_playing = n;
        }
        if let Some(w) = u.weather {
            self.wdata.weather = w;
        }
        if let Some(Some((lat, lon))) = u.location {
            self.layout.settings.latitude = lat;
            self.layout.settings.longitude = lon;
            self.save_layout();
        }
        if let Some((photo, empty)) = u.photo {
            self.wdata.photo = photo;
            self.wdata.photos_empty = empty;
        }
        if self.open == Some(PanelKind::NotificationCenter) {
            self.render();
        }
    }

    /// A press on a widget in normal mode.
    fn widget_press(&mut self, index: usize, x: f32, y: f32) {
        let Some(spec) = self.layout.widgets.get(index).copied() else {
            return;
        };
        match spec.kind {
            WidgetKind::Weather => {
                let st = &mut self.layout.settings;
                if !st.weather_enabled {
                    st.weather_enabled = true;
                } else {
                    st.celsius = !st.celsius;
                }
                self.wdata.weather = widgets::WeatherState::Loading;
                self.last_weather = None;
                self.save_layout();
            }
            WidgetKind::FlipClock => {
                self.layout.settings.flip_24h = !self.layout.settings.flip_24h;
                self.save_layout();
            }
            WidgetKind::Photos => {
                self.photo_bump += 1;
                self.last_photo_slot = None;
            }
            WidgetKind::NowPlaying => {
                let Some(p) = self.placed.iter().find(|p| p.index == index) else {
                    return;
                };
                if let Some(cmd) =
                    widgets::now_playing_button(p.bounds.w, p.bounds.h, spec.size, x, y)
                {
                    self.run_then_read(move || {
                        controls::transport(cmd);
                    });
                }
            }
            _ => {}
        }
    }

    /// The "Edit Widgets" / "Done" pill, centred in the widget header (before scrolling).
    fn edit_pill(&self) -> Box2 {
        let w = if self.editing { 64.0 } else { 112.0 };
        Box2::new(
            self.header.x + (self.header.w - w) / 2.0,
            self.header.y + 1.0,
            w,
            26.0,
        )
    }

    /// A click on the Notification Center's widget header or canvas. `true` if it was one.
    fn nc_widget_click(&mut self, px: f32, py: f32) -> bool {
        let pad = macoz_core::panels::PANEL_PADDING;
        let cy = py + self.scroll;
        if self.edit_pill().contains(px, cy) {
            self.editing = !self.editing;
            self.widget_drag = None;
            return true;
        }
        let (lx, ly) = (px - pad, cy - self.canvas_top);
        if self.editing {
            match edit_hit(&self.placed, &self.chips, lx, ly) {
                Some(WidgetAction::Remove(i)) => {
                    self.layout.remove(i);
                    self.save_layout();
                }
                Some(WidgetAction::CycleSize(i)) => {
                    self.layout.cycle_size(i);
                    self.save_layout();
                }
                Some(WidgetAction::Add(kind)) => {
                    self.layout.add(kind);
                    self.save_layout();
                }
                Some(WidgetAction::Press(_)) | None => return ly >= 0.0,
            }
            return true;
        }
        if let Some(p) = self
            .placed
            .iter()
            .find(|p| p.bounds.contains(lx, ly))
            .copied()
        {
            self.widget_press(p.index, lx - p.bounds.x, ly - p.bounds.y);
            return true;
        }
        false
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
        if self.open == Some(PanelKind::NotificationCenter) {
            if self.editing {
                let (lx, ly) = (
                    px - macoz_core::panels::PANEL_PADDING,
                    py + self.scroll - self.canvas_top,
                );
                if let Some(WidgetAction::Press(index)) =
                    edit_hit(&self.placed, &self.chips, lx, ly)
                {
                    self.widget_drag = Some(WidgetDrag {
                        index,
                        start: (px, py),
                        moved: false,
                        over: None,
                    });
                }
            }
            return;
        }
        if self.open != Some(PanelKind::ControlCenter) {
            return;
        }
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

    fn pointer_moved(&mut self, x: i32, y: i32) {
        if self.drag.is_some() {
            self.drag_to(x);
        }
        let (px, py) = self.to_panel(x, y);
        let (scroll, top) = (self.scroll, self.canvas_top);
        if let Some(d) = self.widget_drag.as_mut() {
            if !d.moved && (px - d.start.0).hypot(py - d.start.1) < DRAG_SLOP {
                return;
            }
            d.moved = true;
            let over = drop_index(
                &self.placed,
                px - macoz_core::panels::PANEL_PADDING,
                py + scroll - top,
            );
            if over != d.over {
                d.over = over;
                self.render();
            }
        }
    }

    fn wheel(&mut self, delta: i32) {
        if self.open != Some(PanelKind::NotificationCenter) {
            return;
        }
        let max = (self.content_height - self.height).max(0.0);
        let next = (self.scroll - delta as f32 / 120.0 * SCROLL_STEP).clamp(0.0, max);
        if (next - self.scroll).abs() > 0.5 {
            self.scroll = next;
            self.render();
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
        if px < 0.0 || py < 0.0 || px >= self.width() || py >= self.height {
            self.widget_drag = None;
            return;
        }
        if self.open == Some(PanelKind::NotificationCenter) {
            if let Some(d) = self.widget_drag.take() {
                if d.moved {
                    if let Some(to) = d.over.filter(|to| *to != d.index) {
                        self.layout.move_to(d.index, to);
                        self.save_layout();
                    }
                    self.relayout();
                    self.render();
                    return;
                }
            }
            if self.nc_widget_click(px, py) {
                self.relayout();
                self.render();
                return;
            }
            if let Some(action) = nc_hit(&self.nc_elements, px, py + self.scroll) {
                debug!(?action, "notification action");
                self.perform_nc(action);
            }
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

    fn apply(&mut self, update: Update) {
        if let Update::Widgets(u) = update {
            self.apply_widgets(*u);
            return;
        }
        self.reading = false;
        if self.open.is_none() {
            return;
        }
        match update {
            Update::Widgets(_) => {}
            Update::Cc(snap) => {
                if self.open != Some(PanelKind::ControlCenter) {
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
            }
            Update::Nc { access, list } => {
                if self.open != Some(PanelKind::NotificationCenter) {
                    return;
                }
                self.nc.access = access;
                self.nc.notifications = list;
                let present: Vec<String> = self
                    .nc
                    .notifications
                    .iter()
                    .map(|n| n.app_id.clone())
                    .collect();
                self.nc.expanded.retain(|a| present.contains(a));
            }
        }
        self.relayout();
        self.render();
    }

    fn perform_nc(&mut self, action: NcAction) {
        match action {
            NcAction::ToggleFocus => {
                let on = !self.nc.focus;
                if let Err(err) = controls::set_focus(on) {
                    warn!(error = %err, "could not change Focus");
                }
                self.nc.focus = controls::focus_on();
            }
            NcAction::ToggleGroup(app) => {
                if let Some(i) = self.nc.expanded.iter().position(|a| *a == app) {
                    self.nc.expanded.remove(i);
                } else {
                    self.nc.expanded.push(app);
                }
            }
            NcAction::Dismiss(id) => {
                self.nc.notifications.retain(|n| n.id != id);
                self.run_then_read(move || {
                    notifications::remove(id);
                });
            }
            NcAction::ClearApp(app) => {
                let ids: Vec<u32> = self
                    .nc
                    .notifications
                    .iter()
                    .filter(|n| n.app_id == app)
                    .map(|n| n.id)
                    .collect();
                self.nc.notifications.retain(|n| n.app_id != app);
                self.run_then_read(move || {
                    for id in ids {
                        notifications::remove(id);
                    }
                });
            }
            NcAction::ClearAll => {
                self.nc.notifications.clear();
                self.run_then_read(|| {
                    notifications::clear();
                });
            }
            NcAction::OpenSource(id) => {
                if let Some(n) = self.nc.notifications.iter().find(|n| n.id == id).cloned() {
                    info!(app = %n.app_name, "opening the app a notification came from");
                    apps::launch_detached(&n.app_id);
                    self.run_then_read(move || {
                        notifications::remove(id);
                    });
                }
                self.close();
                return;
            }
            NcAction::RequestAccess => {
                self.run_then_read(|| {
                    notifications::request_access();
                });
            }
            NcAction::OpenSettings(uri) => {
                apps::shell_open_detached(uri.to_string());
                self.close();
                return;
            }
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
                    && (cx as f32) < bx + self.width() * s
                    && (cy as f32) >= by
                    && (cy as f32) < by + self.height * s)
            })
            && self.drag.is_none();
        if pointer::escape_down() || outside {
            self.close();
            return;
        }
        self.keyboard();
    }

    /// Update the badge file in the background (only possible with package identity).
    fn refresh_badges(&mut self) {
        if self.open.is_some() || macoz_winapi::package::current_package_full_name().is_none() {
            return;
        }
        let tx = self.tx.clone();
        let _ = std::thread::Builder::new()
            .name("macoz-badges".into())
            .spawn(move || {
                let _com = ComApartment::enter();
                let _ = tx.send(gather_notifications());
            });
    }

    fn tick(&mut self) {
        if self.open.is_none() {
            return;
        }
        while let Ok(update) = self.rx.try_recv() {
            self.apply(update);
        }
        self.ticks += 1;
        // Within a quarter second Windows' own UI and ours agree on the cheap values.
        let (dark, focus) = (controls::dark_mode(), controls::focus_on());
        let mut changed = dark != self.model.dark_mode || focus != self.model.focus;
        self.model.dark_mode = dark;
        self.model.focus = focus;
        // Audio is read once a second (the budget's floor); the registry values above are cheap.
        if self.drag.is_none() && self.open == Some(PanelKind::ControlCenter) && self.ticks % 4 == 0
        {
            if let Some((level, muted, _)) = controls::volume_and_output() {
                if self.model.volume != Some((level, muted)) {
                    self.model.volume = Some((level, muted));
                    changed = true;
                }
            }
        }
        // Notifications change rarely; the Control Center's radios and sessions are read faster.
        let every = if self.open == Some(PanelKind::NotificationCenter) {
            20
        } else {
            8
        };
        if self.ticks % every == 0 {
            self.start_read();
        }
        if self.open == Some(PanelKind::NotificationCenter) {
            self.schedule_widgets();
            let battery = clock_power::battery();
            let minute = clock_power::local_now().minute;
            if battery != self.wdata.laptop || minute != self.last_minute {
                self.wdata.laptop = battery;
                self.last_minute = minute;
                changed = true;
            }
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
        tracing::error!(panic = %info, "PANIC in macoz-panels");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;
    let _config = Config::load_or_create()?;
    let window = LayeredWindow::create(PANELS_WINDOW_CLASS, "Macoz Panels")?;
    let mut panels = Panels::new(window)?;
    panels.window.set_visible(false);
    panels.window.set_timer(BADGE_TIMER, BADGE_MS);
    info!(package = ?macoz_winapi::package::current_package_full_name(), "panels ready");

    let started = Instant::now();
    'run: while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::AppMessage(code) => {
                    if let Some(kind) = PanelKind::from_code(code) {
                        match kind {
                            PanelKind::ControlCenter | PanelKind::NotificationCenter => {
                                panels.open_panel(kind)
                            }
                        }
                    }
                }
                SurfaceEvent::Timer(DISMISS_TIMER) => panels.check_dismiss(),
                SurfaceEvent::Timer(REFRESH_TIMER) => panels.tick(),
                SurfaceEvent::Timer(BADGE_TIMER) => panels.refresh_badges(),
                SurfaceEvent::PointerDown { x, y } => panels.pointer_down(x, y),
                SurfaceEvent::PointerMove { x, y } => panels.pointer_moved(x, y),
                SurfaceEvent::Wheel { delta, .. } => panels.wheel(delta),
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Left,
                } => panels.clicked(x, y),
                SurfaceEvent::CaptureLost => {
                    panels.drag = None;
                    panels.widget_drag = None;
                }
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
