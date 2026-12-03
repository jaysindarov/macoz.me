//! `lumen-menubar` — the menu bar surface. **Phase 2** (`plan.md`).
//!
//! Status bar, not per-app menus (`knowledge.md` #7.1): a top appbar that reserves its strip,
//! the name of the app in front on the left, and status items on the right (Bluetooth, volume,
//! keyboard layout, Do Not Disturb, network, battery, Spotlight, Control Center, clock).
//! Clicking an item opens the matching Windows settings page; clicking the clock opens a month
//! calendar popover. The popover lives in the bar's own window (transparent pixels let the
//! pointer through) and is light-dismissed by holding the pointer while it is open.
//!
//! Event-driven like the dock: shell hooks for the focused app, one timer aimed at the next
//! minute for the clock, and a 10 s timer for the status items. Nothing polls faster.

#![forbid(unsafe_code)]
// A GUI program: no console window.
#![windows_subsystem = "windows"]

mod plugins;
mod render;

use anyhow::{Context, Result};
use lumen_core::dock::{match_window, AppRecord, WindowRecord};
use lumen_core::ipc::MENUBAR_WINDOW_CLASS;
use lumen_core::menubar::{
    about_text, app_menu, calendar_hit, clock_text, lumen_confirmation, lumen_menu,
    ms_until_next_minute, popover_left, settings_uri, shift_month, visible_items, AppCommand,
    Battery, CalendarHit, CalendarMetrics, ItemKind, LumenCommand, MenuItemSpec, Metrics, Status,
};
use lumen_core::text::Fonts;
use lumen_core::{logging, Config, Edge, ShellEvent};
use lumen_winapi::appbar::AppBar;
use lumen_winapi::apps::{self, ComApartment};
use lumen_winapi::clock_power;
use lumen_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use lumen_winapi::menu::{self, MenuEntry, Placement};
use lumen_winapi::monitor::{self, Monitor};
use lumen_winapi::status as readers;
use lumen_winapi::tray_mirror::{self, ClickButton};
use lumen_winapi::{dialog, dpi, pointer, power, taskbar, tray, window_list};
use std::collections::HashMap;
use tracing::{debug, info, warn};

/// Fires at the next minute boundary (re-armed each time).
const CLOCK_TIMER: usize = 2;
/// Re-reads the status items (battery, network, volume, ...).
const STATUS_TIMER: usize = 3;
const STATUS_INTERVAL_MS: u32 = 10_000;
/// Bluetooth is read every this many status ticks: it is the slowest reader.
const BLUETOOTH_EVERY: u32 = 3;
/// Re-reads which apps use the microphone, camera or location. These dots are a privacy
/// feature, so they should appear within a couple of seconds, not ten.
const PRIVACY_TIMER: usize = 5;
const PRIVACY_INTERVAL_MS: u32 = 2_000;
/// Auto-hide: fires shortly after the pointer leaves, to slide the bar away.
const HIDE_TIMER: usize = 6;
/// While the popover is open: checks for a click outside it, or Escape.
const DISMISS_TIMER: usize = 4;
const DISMISS_INTERVAL_MS: u32 = 60;
/// Popover margin from the bar's edges, in logical pixels.
const POPOVER_MARGIN: f32 = 8.0;

/// The calendar popover: which month it is showing.
#[derive(Clone, Copy)]
struct Popover {
    year: u16,
    month: u8,
    /// The window in front when it opened: it re-announcing itself must not dismiss the popover.
    opened_over: Option<lumen_core::WindowId>,
}

struct Bar {
    window: LayeredWindow,
    appbar: Option<AppBar>,
    metrics: Metrics,
    monitor: Monitor,
    scale: f32,
    /// The window: the bar, taller while the popover is open.
    size: (u32, u32),
    bar_height: u32,
    fonts: Fonts,
    apps: Vec<AppRecord>,
    pixels: Vec<u8>,
    // What is shown.
    app_name: String,
    clock: String,
    status: Status,
    status_ticks: u32,
    layout: render::Layout,
    popover: Option<Popover>,
    /// The privacy tooltip is showing for the dot at this item index.
    tip_for: Option<ItemKind>,
    /// Mirror other apps' tray icons (config `menubar.tray_mirror`).
    tray_mirror: bool,
    hidden_tray: Vec<String>,
    follow_focus: bool,
    autohide: bool,
    /// An auto-hide bar is slid up out of the screen, a strip left to catch the pointer.
    hidden: bool,
    hide_at: Option<std::time::Instant>,
    config_mtime: Option<std::time::SystemTime>,
    tray_icons: Vec<lumen_core::tray_items::TrayIcon>,
    /// Apps that connected through the SDK pipe (`lumen_core::sdk`), if plugins are on.
    plugins: Option<plugins::Host>,
    /// The plugin items behind the `plugin:` keys in `tray_icons`.
    plugin_by_key: HashMap<String, lumen_core::sdk::Item>,
    tray_pixmaps: HashMap<String, tiny_skia::Pixmap>,
    calendar_metrics: CalendarMetrics,
    first_weekday: u8,
    use_24h: bool,
    /// For screenshots and tests on a PC without the hardware: `LUMEN_FAKE_BATTERY=78c` and
    /// `LUMEN_FAKE_STATUS=wifi:4,bluetooth:on,volume:50,input:EN,dnd`.
    fake_battery: Option<Battery>,
    fake_status: Option<String>,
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
        let monitor =
            monitor::choose(config.menubar.monitor == lumen_core::config::DockMonitor::Focused)?;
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
            bar_height: 1,
            fonts,
            apps,
            pixels: Vec::new(),
            app_name: String::new(),
            clock: String::new(),
            status: Status::default(),
            status_ticks: 0,
            layout: render::Layout::default(),
            popover: None,
            tip_for: None,
            tray_mirror: config.menubar.tray_mirror,
            hidden_tray: config.menubar.hidden_tray_icons.clone(),
            follow_focus: config.menubar.monitor == lumen_core::config::DockMonitor::Focused,
            autohide: config.menubar.autohide,
            hidden: false,
            hide_at: None,
            config_mtime: None,
            tray_icons: Vec::new(),
            plugins: None,
            plugin_by_key: HashMap::new(),
            tray_pixmaps: HashMap::new(),
            calendar_metrics: CalendarMetrics::default(),
            first_weekday: clock_power::first_weekday(),
            use_24h: config
                .menubar
                .clock_24h
                .unwrap_or_else(clock_power::uses_24h),
            fake_battery: fake_battery_from_env(),
            fake_status: std::env::var("LUMEN_FAKE_STATUS").ok(),
        };
        bar.compute_geometry();
        Ok(bar)
    }

    /// Full width of the monitor, one bar tall on its top edge; taller while the popover is
    /// open, to hold it and its shadow.
    fn compute_geometry(&mut self) {
        self.scale = self.monitor.scale();
        self.bar_height = (self.metrics.height * self.scale).ceil() as u32;
        let popover = if self.popover.is_none() && self.tip_for.is_some() {
            (render::TIP_ROOM * self.scale).ceil() as u32
        } else if self.popover.is_some() {
            ((render::POPOVER_GAP + self.calendar_metrics.height() + render::POPOVER_SHADOW)
                * self.scale)
                .ceil() as u32
        } else {
            0
        };
        self.size = (
            self.monitor.rect.width().max(1) as u32,
            self.bar_height + popover,
        );
    }

    fn reserve_space(&mut self) -> Result<()> {
        if self.autohide {
            // An auto-hide bar takes no screen space.
            self.appbar = None;
            return Ok(());
        }
        if self.appbar.is_none() {
            self.appbar = Some(AppBar::register(&self.window, Edge::Top)?);
        }
        if let Some(appbar) = &self.appbar {
            let granted = appbar.reserve(self.bar_height as i32)?;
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

    /// Re-read the status items. Returns true if anything changed.
    fn refresh_status(&mut self) -> bool {
        let tick = self.status_ticks;
        self.status_ticks = self.status_ticks.wrapping_add(1);
        let mut status = Status {
            battery: self.fake_battery.or_else(clock_power::battery),
            network: readers::network(),
            bluetooth: if tick % BLUETOOTH_EVERY == 0 {
                readers::bluetooth()
            } else {
                self.status.bluetooth
            },
            volume: readers::volume(),
            input_language: readers::input_language(),
            do_not_disturb: readers::do_not_disturb(),
            privacy: self.status.privacy.clone(),
            tray: self.status.tray.clone(),
        };
        if let Some(spec) = &self.fake_status {
            status = status.with_fakes(spec);
        }
        if status == self.status {
            return false;
        }
        self.status = status;
        true
    }

    /// Re-read which other apps have notification-area icons. The icons are decoded once per
    /// registry key. Returns true if the set changed.
    fn refresh_tray(&mut self) -> bool {
        let mut icons = if self.tray_mirror {
            lumen_core::tray_items::without_hidden(
                tray_mirror::current_icons(&["lumen-shell", "lumen-dock", "lumen-menubar"]),
                &self.hidden_tray,
            )
        } else {
            Vec::new()
        };
        // Full Shell Mode: the shell is the taskbar and hands us the notification icons.
        icons.extend(full_shell_icons());
        // Apps that asked to be here come after the mirrored ones. The key carries a short hash of
        // the icon, so a plugin that changes its picture gets a fresh decode.
        let items = self.plugins.as_ref().map(|p| p.items()).unwrap_or_default();
        self.plugin_by_key.clear();
        for it in items {
            let key = format!(
                "plugin:{}:{}",
                it.id,
                &lumen_core::sha256::hex(&it.icon_png)[..8]
            );
            let name = if it.tooltip.is_empty() {
                it.name.clone()
            } else {
                it.tooltip.clone()
            };
            icons.push(lumen_core::tray_items::TrayIcon {
                key: key.clone(),
                executable: String::new(),
                name,
                icon_png: it.icon_png.clone(),
            });
            self.plugin_by_key.insert(key, it);
        }
        if icons == self.tray_icons {
            return false;
        }
        for icon in &icons {
            if !self.tray_pixmaps.contains_key(&icon.key) {
                if let Ok(pixmap) = tiny_skia::Pixmap::decode_png(&icon.icon_png) {
                    self.tray_pixmaps.insert(icon.key.clone(), pixmap);
                } else {
                    debug!(name = %icon.name, "tray icon has no usable image; using a placeholder");
                }
            }
        }
        self.status.tray = icons.iter().map(|i| i.key.clone()).collect();
        self.tray_icons = icons;
        true
    }

    /// A click on a plugin's item: its menu if it published one, else a plain click message.
    fn plugin_click(&mut self, key: &str, left: f32, button: ClickButton) {
        let Some(item) = self.plugin_by_key.get(key).cloned() else {
            return;
        };
        let Some(host) = self.plugins.as_ref() else {
            return;
        };
        if item.menu.is_empty() {
            host.click(
                &item.id,
                if button == ClickButton::Right {
                    "right"
                } else {
                    "left"
                },
            );
            return;
        }
        let entries: Vec<MenuEntry> = item
            .menu
            .iter()
            .map(|e| match e {
                lumen_core::sdk::MenuEntry::Item {
                    text,
                    enabled,
                    checked,
                    ..
                } => MenuEntry::Item {
                    text: text.clone(),
                    checked: *checked,
                    enabled: *enabled,
                },
                lumen_core::sdk::MenuEntry::Separator => MenuEntry::Separator,
            })
            .collect();
        let x = self.monitor.rect.left + left.round() as i32;
        let y = self.monitor.rect.top + self.bar_height as i32;
        let Some(chosen) = menu::popup_placed(&self.window, &entries, x, y, Placement::BelowLeft)
        else {
            return;
        };
        if let Some(lumen_core::sdk::MenuEntry::Item {
            command,
            enabled: true,
            ..
        }) = item.menu.get(chosen)
        {
            info!(plugin = %item.id, %command, "plugin menu command");
            if let Some(host) = self.plugins.as_ref() {
                host.menu_command(&item.id, command);
            }
        }
    }

    /// A click on a mirrored icon goes to the real one. The worker thread does the waiting.
    fn tray_click(&mut self, x: f32, button: ClickButton) -> bool {
        let slack = self.metrics.item_gap * self.scale / 2.0;
        let key = self
            .layout
            .tray
            .iter()
            .find(|(_, x0, x1)| x >= x0 - slack && x < x1 + slack)
            .map(|(k, x0, _)| (k.clone(), *x0));
        let Some((icon, left)) = key.and_then(|(k, x0)| {
            self.tray_icons
                .iter()
                .find(|i| i.key == k)
                .cloned()
                .map(|i| (i, x0))
        }) else {
            return false;
        };
        if let Some(index) = icon
            .key
            .strip_prefix("full:")
            .and_then(|k| k.split(':').next())
            .and_then(|i| i.parse::<usize>().ok())
        {
            let b = if button == ClickButton::Right { 1 } else { 0 };
            if !tray::post_tray_click(index, b) {
                warn!("the shell did not take the notification-icon click");
            }
            return true;
        }
        if icon.key.starts_with("plugin:") {
            self.plugin_click(&icon.key.clone(), left, button);
            return true;
        }
        info!(name = %icon.name, ?button, "proxying a click to a tray icon");
        tray_mirror::proxy_click_detached(icon, button);
        true
    }

    /// Re-read who is using the microphone, camera and location.
    fn refresh_privacy(&mut self) -> bool {
        let mut privacy = lumen_core::menubar::sensors_in_use(&readers::privacy_readings());
        if let Some(spec) = &self.fake_status {
            privacy = Status {
                privacy,
                ..Status::default()
            }
            .with_fakes(spec)
            .privacy;
        }
        if privacy == self.status.privacy {
            return false;
        }
        self.status.privacy = privacy;
        if self.status.privacy.is_empty() {
            self.tip_for = None;
            self.compute_geometry();
        }
        true
    }

    /// Show or hide the privacy tooltip as the pointer moves over the bar.
    fn hover(&mut self, x: i32, y: i32) {
        let over = if y >= 0 && (y as u32) < self.bar_height {
            self.layout
                .items
                .iter()
                .find(|(k, x0, x1)| {
                    *k == ItemKind::Privacy && (x as f32) >= *x0 - 4.0 && (x as f32) < *x1 + 4.0
                })
                .map(|(k, _, _)| *k)
        } else if self.tip_for.is_some() && self.popover.is_none() {
            return; // moving down onto the tooltip keeps it
        } else {
            None
        };
        if over != self.tip_for && self.popover.is_none() {
            self.tip_for = over;
            self.compute_geometry();
            self.render();
        }
    }

    /// The tooltip: left edge and lines, for the dot under the pointer. All sensors in use are
    /// listed, since the dots are small and close together.
    fn tip(&self) -> Option<(f32, Vec<String>)> {
        self.tip_for?;
        let left = self
            .layout
            .items
            .iter()
            .find(|(k, _, _)| *k == ItemKind::Privacy)
            .map(|(_, x0, _)| *x0)?;
        let lines: Vec<String> = lumen_core::menubar::privacy_summary(&self.status.privacy)
            .lines()
            .map(str::to_string)
            .collect();
        (!lines.is_empty()).then_some((left, lines))
    }

    /// The keyboard layout belongs to the window in front, so it is re-read on focus changes.
    fn refresh_input(&mut self) -> bool {
        let code = readers::input_language();
        let code = match (&self.fake_status, code) {
            (Some(_), _) if self.status.input_language.is_some() => return false,
            (_, code) => code,
        };
        if code == self.status.input_language {
            return false;
        }
        self.status.input_language = code;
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
                    None => {
                        let program = w
                            .executable
                            .as_deref()
                            .and_then(|e| e.rsplit(['\\', '/']).next())
                            .map(|f| f.rsplit_once('.').map_or(f, |(stem, _)| stem).to_string());
                        match program {
                            Some(p) => lumen_core::menubar::friendly_program_name(&p, &w.title),
                            None => w.title,
                        }
                    }
                }
            })
            .unwrap_or_else(|| "Desktop".to_string());
        if name == self.app_name {
            return false;
        }
        self.app_name = name;
        true
    }

    /// Where the popover's left edge is, in window pixels. The clock is the rightmost item, so
    /// the popover hangs from the bar's right padding.
    fn popover_left_px(&self) -> f32 {
        let s = self.scale;
        let anchor = self.size.0 as f32 - self.metrics.padding_x * s;
        popover_left(
            anchor,
            self.calendar_metrics.width * s,
            self.size.0 as f32,
            POPOVER_MARGIN * s,
        )
    }

    fn render(&mut self) {
        let items = visible_items(&self.status);
        let today = clock_power::local_now();
        let left = self.popover_left_px();
        let first_weekday = self.first_weekday;
        let calendar = self.popover.map(|p| render::CalendarView {
            left,
            year: p.year,
            month: p.month,
            first_weekday,
            today: (today.year, today.month, today.day),
            metrics: &self.calendar_metrics,
        });
        let tip = self.tip();
        let frame = render::Frame {
            width: self.size.0,
            height: self.size.1,
            bar_height: self.bar_height,
            scale: self.scale,
            metrics: &self.metrics,
            app_name: &self.app_name,
            clock: &self.clock,
            items: &items,
            calendar,
            tip: tip.as_ref().map(|(left, lines)| (*left, lines.as_slice())),
            tray_icons: &self.tray_pixmaps,
            hidden: self.hidden,
        };
        let mut pixels = std::mem::take(&mut self.pixels);
        let layout = render::draw(&frame, &mut self.fonts, &mut pixels);
        self.pixels = pixels;
        let Some(layout) = layout else {
            warn!("could not draw the menu bar");
            return;
        };
        self.layout = layout;
        let rise = if self.hidden {
            self.bar_height as i32
                - (lumen_core::dock::AUTOHIDE_STRIP_PX as f32 * self.scale).ceil() as i32
        } else {
            0
        };
        if let Err(err) = self.window.present(
            self.monitor.rect.left,
            self.monitor.rect.top - rise,
            self.size.0 as i32,
            self.size.1 as i32,
            &self.pixels,
        ) {
            warn!(error = %err, "could not present the menu bar");
        }
    }

    fn open_popover(&mut self) {
        let now = clock_power::local_now();
        self.popover = Some(Popover {
            year: now.year,
            month: now.month,
            opened_over: window_list::foreground(),
        });
        self.window.set_timer(DISMISS_TIMER, DISMISS_INTERVAL_MS);
        self.compute_geometry();
        self.render();
    }

    fn close_popover(&mut self) {
        if self.popover.take().is_none() {
            return;
        }
        debug!("popover closed");
        self.window.kill_timer(DISMISS_TIMER);
        self.compute_geometry();
        self.render();
    }

    /// Open the menu at the left end of the bar (`MenuItemSpec` lines) below an item and run
    /// the choice. The menu is native and modal; the bar does nothing else while it is open.
    fn show_menu<C: Copy>(&mut self, lines: &[MenuItemSpec<C>], left: f32) -> Option<C> {
        let entries: Vec<MenuEntry> = lines
            .iter()
            .map(|l| match l {
                MenuItemSpec::Command { text, enabled, .. } => MenuEntry::Item {
                    text: text.clone(),
                    checked: false,
                    enabled: *enabled,
                },
                MenuItemSpec::Separator => MenuEntry::Separator,
            })
            .collect();
        let x = self.monitor.rect.left + left.round() as i32;
        let y = self.monitor.rect.top + self.bar_height as i32;
        let chosen = menu::popup_placed(&self.window, &entries, x, y, Placement::BelowLeft)?;
        match lines.get(chosen)? {
            MenuItemSpec::Command { command, .. } => Some(*command),
            MenuItemSpec::Separator => None,
        }
    }

    fn lumen_menu_clicked(&mut self, left: f32) {
        self.close_popover();
        let Some(command) = self.show_menu(&lumen_menu(), left) else {
            return;
        };
        if let Some((title, question)) = lumen_confirmation(command) {
            if !dialog::confirm(title, question) {
                info!(?command, "declined");
                return;
            }
        }
        info!(?command, "running a Lumen menu command");
        run_lumen_command(command);
    }

    fn app_menu_clicked(&mut self, left: f32) {
        self.close_popover();
        let Some(lines) = app_menu(Some(&self.app_name)) else {
            return;
        };
        // The window in front now; opening the menu will move the foreground for a moment.
        let Some(front) = window_list::foreground() else {
            return;
        };
        // The app's own menu (SDK), when it published one, comes first.
        let theirs = self.plugins.as_ref().and_then(|p| p.app_menu_for_front());
        if let Some((conn, entries)) = theirs {
            let mut shown: Vec<MenuEntry> = entries
                .iter()
                .map(|e| match e {
                    lumen_core::sdk::MenuEntry::Item {
                        text,
                        enabled,
                        checked,
                        ..
                    } => MenuEntry::Item {
                        text: text.clone(),
                        checked: *checked,
                        enabled: *enabled,
                    },
                    lumen_core::sdk::MenuEntry::Separator => MenuEntry::Separator,
                })
                .collect();
            shown.push(MenuEntry::Separator);
            for l in &lines {
                shown.push(match l {
                    MenuItemSpec::Command { text, enabled, .. } => MenuEntry::Item {
                        text: text.clone(),
                        checked: false,
                        enabled: *enabled,
                    },
                    MenuItemSpec::Separator => MenuEntry::Separator,
                });
            }
            let x = self.monitor.rect.left + left.round() as i32;
            let y = self.monitor.rect.top + self.bar_height as i32;
            let Some(chosen) = menu::popup_placed(&self.window, &shown, x, y, Placement::BelowLeft)
            else {
                return;
            };
            if chosen < entries.len() {
                if let lumen_core::sdk::MenuEntry::Item {
                    command,
                    enabled: true,
                    ..
                } = &entries[chosen]
                {
                    info!(%command, app = %self.app_name, "app menu command sent to the app");
                    if let Some(p) = self.plugins.as_ref() {
                        p.app_menu_command(conn, command);
                    }
                }
                return;
            }
            let Some(MenuItemSpec::Command { command, .. }) = lines.get(chosen - entries.len() - 1)
            else {
                return;
            };
            self.run_app_command(*command, front);
            return;
        }
        let Some(command) = self.show_menu(&lines, left) else {
            return;
        };
        self.run_app_command(command, front);
    }

    fn run_app_command(&mut self, command: AppCommand, front: lumen_core::WindowId) {
        let windows = window_list::windows_of_same_program(front);
        info!(?command, windows = windows.len(), app = %self.app_name, "running an app menu command");
        match command {
            AppCommand::Hide => windows.into_iter().for_each(window_list::minimize),
            AppCommand::Quit => {
                for id in windows {
                    window_list::close(id);
                }
            }
        }
    }

    /// A left click at window pixel (`x`, `y`).
    fn clicked(&mut self, x: i32, y: i32) {
        debug!(x, y, popover = self.popover.is_some(), "click");
        let (xf, yf) = (x as f32, y as f32);
        let s = self.scale;
        let below_bar = yf >= self.bar_height as f32;

        if let (Some(popover), true) = (
            self.popover,
            below_bar || xf < 0.0 || xf >= self.size.0 as f32,
        ) {
            // A click below the bar, while the popover holds the pointer, belongs to it.
            let view_left = self.popover_left_px();
            let top = self.bar_height as f32 + render::POPOVER_GAP * s;
            let hit = calendar_hit(
                (xf - view_left) / s,
                (yf - top) / s,
                popover.year,
                popover.month,
                self.first_weekday,
                &self.calendar_metrics,
            );
            match hit {
                None => self.close_popover(),
                Some(CalendarHit::PreviousMonth) => self.shift_popover(-1),
                Some(CalendarHit::NextMonth) => self.shift_popover(1),
                Some(CalendarHit::Title) => {
                    let now = clock_power::local_now();
                    self.popover = Some(Popover {
                        year: now.year,
                        month: now.month,
                        ..popover
                    });
                    self.render();
                }
                Some(CalendarHit::Day(_) | CalendarHit::Background) => {}
            }
            return;
        }
        if yf < 0.0 {
            self.close_popover();
            return;
        }

        if yf < self.bar_height as f32 {
            if let Some((x0, x1)) = self
                .layout
                .lumen
                .filter(|(a, b)| xf >= a - 6.0 * s && xf < b + 6.0 * s)
            {
                let _ = x1;
                self.lumen_menu_clicked(x0 - 4.0 * s);
                return;
            }
            if let Some((x0, _)) = self.layout.app_name.filter(|(a, b)| xf >= *a && xf < *b) {
                self.app_menu_clicked(x0);
                return;
            }
        }
        if self.tray_click(xf, ClickButton::Left) {
            self.close_popover();
            return;
        }
        let slack = self.metrics.item_gap * s / 2.0;
        let kind = self
            .layout
            .items
            .iter()
            .find(|(_, x0, x1)| xf >= x0 - slack && xf < x1 + slack)
            .map(|(k, _, _)| *k);
        match kind {
            Some(ItemKind::Clock) => {
                if self.popover.is_some() {
                    self.close_popover();
                    return;
                }
                // The Notification Center holds the calendar too; without the panels process the
                // bar's own calendar popover still works.
                let code = lumen_core::panels::PanelKind::NotificationCenter.code();
                if !layered::post_to_surface(lumen_core::ipc::PANELS_WINDOW_CLASS, code) {
                    self.open_popover();
                }
            }
            Some(ItemKind::ControlCenter) => {
                self.close_popover();
                let code = lumen_core::panels::PanelKind::ControlCenter.code();
                if !layered::post_to_surface(lumen_core::ipc::PANELS_WINDOW_CLASS, code) {
                    info!(
                        "the panels process is not running; opening Windows quick settings instead"
                    );
                    apps::shell_open_detached("ms-settings:".to_string());
                }
            }
            Some(ItemKind::Spotlight) => {
                self.close_popover();
                layered::allow_foreground_for(lumen_core::ipc::SPOTLIGHT_WINDOW_CLASS);
                if !layered::post_to_surface(
                    lumen_core::ipc::SPOTLIGHT_WINDOW_CLASS,
                    lumen_core::ipc::SPOTLIGHT_OPEN_SEARCH,
                ) {
                    info!("the search process is not running; opening Windows search instead");
                    apps::shell_open_detached("search-ms:".to_string());
                }
            }
            Some(kind) => {
                self.close_popover();
                if let Some(uri) = settings_uri(kind) {
                    info!(?kind, uri, "opening settings");
                    apps::shell_open_detached(uri.to_string());
                }
            }
            None => self.close_popover(),
        }
    }

    /// Close the popover on Escape, or on a mouse button pressed outside the window's drawn
    /// parts (the bar and the popover). Runs on `DISMISS_TIMER`, which exists only while the
    /// popover is open.
    fn check_dismiss(&mut self) {
        if self.popover.is_none() {
            self.window.kill_timer(DISMISS_TIMER);
            return;
        }
        let escape = pointer::escape_down();
        let outside = pointer::any_button_down()
            && pointer::cursor().is_some_and(|(x, y)| {
                let (lx, ty) = (x - self.monitor.rect.left, y - self.monitor.rect.top);
                let s = self.scale;
                let (px, py) = (
                    self.popover_left_px(),
                    self.bar_height as f32 + render::POPOVER_GAP * s,
                );
                let in_bar =
                    ty >= 0 && ty < self.bar_height as i32 && lx >= 0 && lx < self.size.0 as i32;
                let in_popover = (lx as f32) >= px
                    && (lx as f32) < px + self.calendar_metrics.width * s
                    && (ty as f32) >= py
                    && (ty as f32) < py + self.calendar_metrics.height() * s;
                !in_bar && !in_popover
            });
        if escape || outside {
            debug!(escape, outside, "dismissing the popover");
            self.close_popover();
        }
    }

    fn shift_popover(&mut self, delta: i32) {
        if let Some(p) = self.popover {
            let (year, month) = shift_month(p.year, p.month, delta);
            self.popover = Some(Popover { year, month, ..p });
            self.render();
        }
    }

    /// Slide an auto-hide bar into view.
    fn show_bar(&mut self) {
        self.hide_at = None;
        if self.hidden {
            self.hidden = false;
            self.render();
        }
    }

    /// Start the countdown to hiding, once the pointer has left the bar.
    fn schedule_hide(&mut self) {
        if self.autohide && !self.hidden {
            self.hide_at = Some(
                std::time::Instant::now()
                    + std::time::Duration::from_secs_f32(lumen_core::dock::AUTOHIDE_DELAY_SECS),
            );
            self.window.set_timer(HIDE_TIMER, 250);
        }
    }

    /// Hide an auto-hide bar once the pointer has been away from it for a moment. Runs on
    /// `HIDE_TIMER`, which exists only while a hide is pending.
    fn check_hide(&mut self) {
        let over_bar = pointer::cursor().is_some_and(|(x, y)| {
            x >= self.monitor.rect.left
                && x < self.monitor.rect.right
                && y >= self.monitor.rect.top
                && y < self.monitor.rect.top + self.size.1 as i32
        });
        if !self.autohide || self.hidden || over_bar || self.popover.is_some() {
            self.hide_at = None;
            self.window.kill_timer(HIDE_TIMER);
            return;
        }
        if self
            .hide_at
            .is_some_and(|at| std::time::Instant::now() >= at)
        {
            self.hidden = true;
            self.hide_at = None;
            self.window.kill_timer(HIDE_TIMER);
            self.render();
        }
    }

    /// In follow-focus mode, move to the monitor of the window that just came to the front.
    fn follow_focus_monitor(&mut self) {
        if !self.follow_focus || self.popover.is_some() {
            return;
        }
        if let Ok(target) = monitor::choose(true) {
            if target.rect != self.monitor.rect {
                info!(to = ?target.rect, "following focus to another monitor");
                self.monitor = target;
                if let Err(err) = self.relayout_for_display() {
                    warn!(error = %err, "could not move the menu bar");
                }
            }
        }
    }

    /// Re-read `config.toml` when it changed (never moves or rewrites it).
    fn reload_config(&mut self) {
        let Ok(path) = lumen_core::paths::config_file() else {
            return;
        };
        let mtime = std::fs::metadata(&path).and_then(|m| m.modified()).ok();
        if mtime.is_none() || mtime == self.config_mtime {
            return;
        }
        self.config_mtime = mtime;
        let config = match Config::read_existing() {
            Ok(c) => c,
            Err(err) => {
                warn!(error = %err, "config.toml has an error; keeping the current settings");
                return;
            }
        };
        let follow = config.menubar.monitor == lumen_core::config::DockMonitor::Focused;
        let mut relayout = follow != self.follow_focus || config.menubar.autohide != self.autohide;
        self.follow_focus = follow;
        if config.menubar.autohide != self.autohide {
            info!(
                autohide = config.menubar.autohide,
                "menu bar auto-hide changed"
            );
            self.autohide = config.menubar.autohide;
            self.hidden = false;
            self.hide_at = None;
            if self.autohide {
                self.schedule_hide();
            }
        }
        if config.menubar.hidden_tray_icons != self.hidden_tray
            || config.menubar.tray_mirror != self.tray_mirror
        {
            self.hidden_tray = config.menubar.hidden_tray_icons.clone();
            self.tray_mirror = config.menubar.tray_mirror;
            if !self.tray_mirror {
                self.tray_icons.clear();
                self.status.tray.clear();
                relayout = true;
            } else {
                // Force a re-read: clear what is shown, so an empty result still counts as a change.
                self.tray_icons.clear();
                self.status.tray.clear();
                self.refresh_tray();
                relayout = true;
            }
        }
        if relayout {
            if let Err(err) = self.relayout_for_display() {
                warn!(error = %err, "could not apply the new menu bar settings");
            }
        }
    }

    fn relayout_for_display(&mut self) -> Result<()> {
        self.monitor = monitor::choose(self.follow_focus)?;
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

/// `WM_APP + 18` from the shell in Full Shell Mode: `tray.json` changed.
const FULL_TRAY_CHANGED: u32 = 18;

/// Notification icons the shell collected in Full Shell Mode (`%APPDATA%\Lumen\tray.json`).
/// Keys are `full:<index>:<hash>`; the index is what a click sends back.
fn full_shell_icons() -> Vec<lumen_core::tray_items::TrayIcon> {
    let Some(path) = lumen_core::paths::data_dir()
        .ok()
        .map(|d| d.join("tray.json"))
    else {
        return Vec::new();
    };
    let Ok(text) = std::fs::read_to_string(path) else {
        return Vec::new();
    };
    let Ok(v) = serde_json::from_str::<serde_json::Value>(&text) else {
        return Vec::new();
    };
    let Some(list) = v.get("icons").and_then(|l| l.as_array()) else {
        return Vec::new();
    };
    list.iter()
        .enumerate()
        .filter_map(|(i, e)| {
            let png = lumen_core::sdk::base64_decode(e.get("png")?.as_str()?)?;
            let hash = lumen_core::sha256::hex(&png);
            Some(lumen_core::tray_items::TrayIcon {
                key: format!("full:{i}:{}", &hash[..8]),
                executable: String::new(),
                name: e
                    .get("tip")
                    .and_then(|t| t.as_str())
                    .unwrap_or("")
                    .to_string(),
                icon_png: png,
            })
        })
        .collect()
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
    info!(
        plugins = config.menubar.plugins,
        approved = config.menubar.approved_plugins.len(),
        "bar plugins setting"
    );
    if config.menubar.plugins {
        let class = MENUBAR_WINDOW_CLASS;
        bar.plugins = plugins::Host::start(config.menubar.approved_plugins.clone(), move || {
            layered::post_to_surface(class, plugins::CHANGED);
        });
    }
    bar.refresh_clock();
    bar.refresh_status();
    bar.refresh_app();
    bar.refresh_privacy();
    bar.refresh_tray();
    bar.config_mtime = lumen_core::paths::config_file()
        .ok()
        .and_then(|p| std::fs::metadata(p).and_then(|m| m.modified()).ok());
    if bar.autohide {
        // Visible briefly at start so the user sees where it lives, then it slides away.
        bar.hide_at = Some(std::time::Instant::now() + std::time::Duration::from_secs(2));
        bar.window.set_timer(HIDE_TIMER, 250);
    }
    bar.window.set_timer(STATUS_TIMER, STATUS_INTERVAL_MS);
    bar.window.set_timer(PRIVACY_TIMER, PRIVACY_INTERVAL_MS);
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
                SurfaceEvent::AppMessage(FULL_TRAY_CHANGED) => {
                    if bar.refresh_tray() {
                        bar.render();
                    }
                }
                SurfaceEvent::AppMessage(plugins::CHANGED) => {
                    if bar.refresh_tray() {
                        bar.render();
                    }
                }
                SurfaceEvent::Timer(STATUS_TIMER) => {
                    let status = bar.refresh_status();
                    let tray = bar.refresh_tray();
                    // A focus event can be missed (the Start menu closing leaves no window to
                    // announce); the slow tick corrects the name.
                    let app = bar.refresh_app();
                    bar.reload_config();
                    if status || tray || app {
                        bar.render();
                    }
                }
                SurfaceEvent::ShellHook { code, handle } => {
                    // Another window came to the front: dismiss the popover, and re-read what
                    // depends on the window in front.
                    if let ShellEvent::Activated(front) = ShellEvent::decode(code, handle) {
                        if bar.popover.is_some_and(|p| p.opened_over != front) {
                            debug!("another window came to the front");
                            bar.close_popover();
                        }
                    }
                    let app = bar.refresh_app();
                    bar.follow_focus_monitor();
                    let input = bar.refresh_input();
                    if app || input {
                        bar.render();
                    }
                }
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Left,
                } => bar.clicked(x, y),
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Right,
                } => {
                    if y >= 0 && (y as u32) < bar.bar_height {
                        bar.tray_click(x as f32, ClickButton::Right);
                    }
                }
                // Another window took the pointer, or Alt+Tab: nothing to hold the popover for.
                SurfaceEvent::Timer(DISMISS_TIMER) => bar.check_dismiss(),
                SurfaceEvent::Timer(PRIVACY_TIMER) => {
                    if bar.refresh_privacy() {
                        bar.render();
                    }
                }
                SurfaceEvent::PointerMove { x, y } => {
                    bar.show_bar();
                    bar.hover(x, y);
                }
                SurfaceEvent::Timer(HIDE_TIMER) => bar.check_hide(),
                SurfaceEvent::PointerLeave => {
                    bar.schedule_hide();
                    if bar.tip_for.take().is_some() {
                        bar.compute_geometry();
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

/// Carry out a Lumen menu command. Confirmation, where it applies, was asked by the caller.
fn run_lumen_command(command: LumenCommand) {
    match command {
        LumenCommand::About => {
            dialog::info("About Lumen", &about_text(lumen_core::VERSION));
        }
        LumenCommand::OpenSettings => {
            if !lumen_core::paths::spawn_sibling("lumen-settings.exe", &[]) {
                warn!("lumen-settings.exe is not next to the menu bar");
            }
        }
        LumenCommand::OpenSettingsFile => open_path(lumen_core::paths::config_file()),
        LumenCommand::OpenLogFolder => open_path(lumen_core::paths::log_dir()),
        LumenCommand::LockScreen => {
            if !power::lock_screen() {
                warn!("Windows refused to lock the screen");
            }
        }
        LumenCommand::Sleep => {
            if !power::sleep() {
                warn!("Windows refused to sleep");
            }
        }
        LumenCommand::Restart => report(power::restart()),
        LumenCommand::ShutDown => report(power::shut_down()),
        LumenCommand::LogOut => report(power::log_out()),
        LumenCommand::QuitLumen => {
            if !tray::request_quit() {
                warn!("no Lumen shell is running to quit");
            }
        }
    }
}

fn open_path(path: Result<std::path::PathBuf>) {
    match path {
        Ok(p) => apps::shell_open_detached(p.display().to_string()),
        Err(err) => warn!(error = %err, "could not locate the file to open"),
    }
}

fn report(result: Result<()>) {
    if let Err(err) = result {
        warn!(error = %err, "the command failed");
    }
}
