//! `lumen-menubar` — the menu bar surface. **Phase 2** (`plan.md`).
//!
//! Status bar, not per-app menus (`knowledge.md` #7.1). This first slice is the bar itself: a
//! top appbar that reserves its strip, the name of the app in front on the left, and the
//! battery and clock on the right. The popover calendar, more status items, privacy dots and
//! mirrored tray items come next.
//!
//! Event-driven like the dock: shell hooks for the focused app, one timer aimed at the next
//! minute for the clock, and a slow timer for the battery. Nothing polls faster than that.

#![forbid(unsafe_code)]
// A GUI program: no console window.
#![windows_subsystem = "windows"]

mod render;

use anyhow::{Context, Result};
use lumen_core::dock::{match_window, AppRecord, WindowRecord};
use lumen_core::ipc::MENUBAR_WINDOW_CLASS;
use lumen_core::menubar::{battery_text, clock_text, ms_until_next_minute, Battery, Metrics};
use lumen_core::text::Fonts;
use lumen_core::{logging, Config, Edge};
use lumen_winapi::appbar::AppBar;
use lumen_winapi::apps::{self, ComApartment};
use lumen_winapi::clock_power;
use lumen_winapi::layered::{self, LayeredWindow, SurfaceEvent};
use lumen_winapi::monitor::{self, Monitor};
use lumen_winapi::{dpi, taskbar, tray, window_list};
use tracing::{debug, info, warn};

/// Fires at the next minute boundary (re-armed each time).
const CLOCK_TIMER: usize = 2;
/// Re-reads the battery.
const BATTERY_TIMER: usize = 3;
const BATTERY_INTERVAL_MS: u32 = 30_000;

struct Bar {
    window: LayeredWindow,
    appbar: Option<AppBar>,
    metrics: Metrics,
    monitor: Monitor,
    scale: f32,
    size: (u32, u32),
    fonts: Fonts,
    apps: Vec<AppRecord>,
    pixels: Vec<u8>,
    // What is shown.
    app_name: String,
    clock: String,
    battery: Option<Battery>,
    use_24h: bool,
    /// For screenshots and tests on a PC without a battery: `LUMEN_FAKE_BATTERY=78` or `78c`.
    fake_battery: Option<Battery>,
}

fn fake_battery_from_env() -> Option<Battery> {
    let v = std::env::var("LUMEN_FAKE_BATTERY").ok()?;
    let charging = v.ends_with('c');
    let percent = v.trim_end_matches('c').parse::<u8>().ok()?;
    Some(Battery {
        percent: Some(percent.min(100)),
        charging,
    })
}

impl Bar {
    fn new(window: LayeredWindow, config: &Config) -> Result<Self> {
        let monitor = monitor::choose(false)?;
        let apps = apps::list()
            .context("listing installed apps")?
            .into_iter()
            .map(|a| AppRecord {
                app_id: a.aumid,
                display_name: a.display_name,
                target_path: a.target_path,
            })
            .collect();
        let fonts = Fonts::load_system();
        if fonts.is_empty() {
            warn!("no UI font found; the menu bar will have no text");
        }
        let mut bar = Self {
            window,
            appbar: None,
            metrics: Metrics::default(),
            monitor,
            scale: 1.0,
            size: (1, 1),
            fonts,
            apps,
            pixels: Vec::new(),
            app_name: String::new(),
            clock: String::new(),
            battery: None,
            use_24h: config
                .menubar
                .clock_24h
                .unwrap_or_else(clock_power::uses_24h),
            fake_battery: fake_battery_from_env(),
        };
        bar.compute_geometry();
        Ok(bar)
    }

    /// Full width of the monitor, `height` tall, on its top edge.
    fn compute_geometry(&mut self) {
        self.scale = self.monitor.scale();
        let height = (self.metrics.height * self.scale).ceil() as u32;
        self.size = (self.monitor.rect.width().max(1) as u32, height);
    }

    fn reserve_space(&mut self) -> Result<()> {
        if self.appbar.is_none() {
            self.appbar = Some(AppBar::register(&self.window, Edge::Top)?);
        }
        if let Some(appbar) = &self.appbar {
            let granted = appbar.reserve(self.size.1 as i32)?;
            debug!(?granted, "menu bar space reserved");
        }
        Ok(())
    }

    fn refresh_clock(&mut self) -> bool {
        let now = clock_power::local_now();
        let text = clock_text(&now, self.use_24h);
        // Aim the next wake at the minute change, whatever else woke us meanwhile.
        self.window
            .set_timer(CLOCK_TIMER, ms_until_next_minute(&now));
        if text == self.clock {
            return false;
        }
        self.clock = text;
        true
    }

    fn refresh_battery(&mut self) -> bool {
        let now = self.fake_battery.or_else(clock_power::battery);
        if now == self.battery {
            return false;
        }
        self.battery = now;
        true
    }

    /// The app in front, by the name the dock would give it.
    fn refresh_app(&mut self) -> bool {
        let name = window_list::foreground()
            .and_then(window_list::info)
            .map(|w| {
                let record = WindowRecord {
                    id: w.id,
                    aumid: window_list::app_user_model_id(w.id),
                    executable: w.executable.clone(),
                    title: w.title.clone(),
                    minimized: w.minimized,
                };
                match match_window(&record, &self.apps, &[]) {
                    Some(i) => self.apps[i].display_name.clone(),
                    None => w
                        .executable
                        .as_deref()
                        .and_then(|e| e.rsplit(['\\', '/']).next())
                        .map(|f| f.rsplit_once('.').map_or(f, |(stem, _)| stem).to_string())
                        .unwrap_or(w.title),
                }
            })
            .unwrap_or_else(|| "Desktop".to_string());
        if name == self.app_name {
            return false;
        }
        self.app_name = name;
        true
    }

    fn render(&mut self) {
        let frame = render::Frame {
            width: self.size.0,
            height: self.size.1,
            scale: self.scale,
            metrics: &self.metrics,
            app_name: &self.app_name,
            clock: &self.clock,
            battery: self
                .battery
                .map(|b| (battery_text(&b), b.percent, b.charging)),
        };
        if render::draw(&frame, &mut self.fonts, &mut self.pixels).is_none() {
            warn!("could not draw the menu bar");
            return;
        }
        if let Err(err) = self.window.present(
            self.monitor.rect.left,
            self.monitor.rect.top,
            self.size.0 as i32,
            self.size.1 as i32,
            &self.pixels,
        ) {
            warn!(error = %err, "could not present the menu bar");
        }
    }

    fn relayout_for_display(&mut self) -> Result<()> {
        self.monitor = monitor::choose(false)?;
        self.compute_geometry();
        self.render(); // moves the window first: Windows reserves the edge on the window's monitor
        self.reserve_space()?;
        self.render();
        Ok(())
    }

    /// Get out of the way of full-screen apps, and come back when they close.
    fn fullscreen_app(&mut self, open: bool) {
        info!(open, "full-screen app");
        self.window.set_visible(!open);
        if !open {
            self.render();
        }
    }

    /// Explorer restarted and threw every appbar reservation away: register again.
    fn on_explorer_restart(&mut self) {
        warn!("Explorer restarted; re-reserving the screen edge");
        self.appbar = None;
        if let Err(err) = self.reserve_space() {
            warn!(error = %err, "could not re-reserve the screen edge");
        }
        self.render();
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("menubar")?;
    // With no console a panic message would go nowhere. Unwinding drops the AppBar, so the
    // reserved strip is released even on a panic.
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in lumen-menubar");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;

    let config = Config::load_or_create()?;
    let window = LayeredWindow::create(MENUBAR_WINDOW_CLASS, "Lumen Menu Bar")?;
    let shell_hook = window_list::subscribe_to_shell_events(&window)?;
    layered::watch_shell_hook(shell_hook);
    let taskbar_created = taskbar::taskbar_created_message();
    layered::watch_taskbar_created(taskbar_created);
    lumen_winapi::handle::allow_message_from_lower_privilege(
        &window,
        lumen_winapi::appbar::WM_APPBAR_CALLBACK,
    );
    lumen_winapi::handle::allow_message_from_lower_privilege(&window, taskbar_created);

    let mut bar = Bar::new(window, &config)?;
    bar.refresh_clock();
    bar.refresh_battery();
    bar.refresh_app();
    bar.window.set_timer(BATTERY_TIMER, BATTERY_INTERVAL_MS);
    bar.render(); // places the window; the edge is reserved on the monitor it is on
    bar.reserve_space()?;
    bar.render();
    info!(
        width = bar.size.0,
        height = bar.size.1,
        scale = bar.scale,
        "menu bar ready"
    );

    'run: while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Timer(CLOCK_TIMER) => {
                    if bar.refresh_clock() {
                        bar.render();
                    }
                }
                SurfaceEvent::Timer(BATTERY_TIMER) => {
                    if bar.refresh_battery() {
                        bar.render();
                    }
                }
                SurfaceEvent::ShellHook { .. } => {
                    if bar.refresh_app() {
                        bar.render();
                    }
                }
                SurfaceEvent::TaskbarCreated => bar.on_explorer_restart(),
                SurfaceEvent::AppBarPositionChanged => {
                    if let Err(err) = bar.reserve_space() {
                        warn!(error = %err, "could not renegotiate the screen edge");
                    }
                }
                SurfaceEvent::FullscreenApp(open) => bar.fullscreen_app(open),
                SurfaceEvent::DpiChanged(_) | SurfaceEvent::DisplayChanged => {
                    if let Err(err) = bar.relayout_for_display() {
                        warn!(error = %err, "could not follow the display change");
                    }
                }
                SurfaceEvent::CloseRequested => {
                    info!("close requested");
                    break 'run;
                }
                _ => {}
            }
        }
    }
    // Dropping the bar drops its AppBar, which gives the reserved strip back.
    drop(bar);
    info!("menu bar exited cleanly");
    Ok(())
}
