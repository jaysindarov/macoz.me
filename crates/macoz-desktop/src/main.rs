//! `macoz-desktop` — the desktop surface in Full Shell Mode (`plan.md` Phase 9).
//!
//! With Explorer gone nothing paints the wallpaper or shows the icons on the Desktop folder. This
//! process does: a bottom-of-the-stack window covering the screen (class `Progman`, which programs
//! look for), the wallpaper, the icons of the user's and the public Desktop folders in a grid,
//! double-click to open, a right-click menu, and files dropped onto it are copied to the folder.

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::path::{Path, PathBuf};
use std::time::Instant;

use anyhow::Result;
use macoz_core::desktop_icons::{self, Cells, DoubleClick, Entry};
use macoz_core::geometry::Rect;
use macoz_core::ipc::DESKTOP_WINDOW_CLASS;
use macoz_core::logging;
use macoz_core::panels::Box2;
use macoz_core::text::Fonts;
use macoz_ui::{fill_round, text_rgb};
use macoz_winapi::apps::{self, ComApartment};
use macoz_winapi::layered::{self, Button, LayeredWindow, SurfaceEvent};
use macoz_winapi::menu::{self, MenuEntry, Placement};
use macoz_winapi::monitor::{self, Monitor};
use macoz_winapi::{dpi, icons, registry, tray};
use tiny_skia::{Pixmap, PixmapPaint, Transform};
use tracing::{info, warn};

// Timer id 1 belongs to the frame timer of `LayeredWindow`.
const REFRESH_TIMER: usize = 2;
const ICON: f32 = 48.0;

struct Desktop {
    window: LayeredWindow,
    fonts: Fonts,
    mon: Monitor,
    wallpaper: Option<Pixmap>,
    entries: Vec<Entry>,
    icons: Vec<Option<Pixmap>>,
    rects: Vec<Rect>,
    selected: Option<usize>,
    double: DoubleClick,
    started: Instant,
    pixels: Vec<u8>,
    folders_stamp: Vec<Option<std::time::SystemTime>>,
}

fn desktop_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if let Some(home) = std::env::var_os("USERPROFILE") {
        v.push(PathBuf::from(home).join("Desktop"));
    }
    if let Some(public) = std::env::var_os("PUBLIC") {
        v.push(PathBuf::from(public).join("Desktop"));
    }
    v
}

fn user_desktop() -> Option<PathBuf> {
    desktop_dirs().into_iter().next()
}

fn read_entries() -> Vec<Entry> {
    let mut out = Vec::new();
    for dir in desktop_dirs() {
        let Ok(read) = std::fs::read_dir(&dir) else {
            continue;
        };
        for e in read.flatten() {
            let name = e.file_name().to_string_lossy().to_string();
            if desktop_icons::is_hidden_name(&name) {
                continue;
            }
            let path = e.path();
            out.push(Entry {
                path: path.to_string_lossy().to_string(),
                label: desktop_icons::label_of(&name),
                is_dir: path.is_dir(),
            });
        }
    }
    desktop_icons::arrange(out)
}

fn stamps() -> Vec<Option<std::time::SystemTime>> {
    desktop_dirs()
        .iter()
        .map(|d| std::fs::metadata(d).and_then(|m| m.modified()).ok())
        .collect()
}

fn wallpaper_path() -> Option<String> {
    registry::read_string(
        registry::Root::CurrentUser,
        r"Control Panel\Desktop",
        "WallPaper",
    )
    .filter(|p| !p.is_empty() && Path::new(p).exists())
}

fn to_pixmap(b: &icons::IconBitmap) -> Option<Pixmap> {
    let mut data = b.rgba.clone();
    for px in data.chunks_exact_mut(4) {
        let a = u32::from(px[3]);
        if a != 255 {
            for c in &mut px[..3] {
                *c = (u32::from(*c) * a / 255) as u8;
            }
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(b.width, b.height)?)
}

impl Desktop {
    fn new() -> Result<Self> {
        let window = LayeredWindow::create(DESKTOP_WINDOW_CLASS, "Program Manager")?;
        window.accept_dropped_files();
        let mon = monitor::primary()?;
        let mut d = Self {
            window,
            fonts: Fonts::load_system(),
            mon,
            wallpaper: None,
            entries: Vec::new(),
            icons: Vec::new(),
            rects: Vec::new(),
            selected: None,
            double: DoubleClick::default(),
            started: Instant::now(),
            pixels: Vec::new(),
            folders_stamp: Vec::new(),
        };
        d.reload();
        Ok(d)
    }

    fn reload(&mut self) {
        self.mon = monitor::primary().unwrap_or(self.mon);
        let s = self.mon.scale();
        self.entries = read_entries();
        self.icons = self
            .entries
            .iter()
            .map(|e| {
                icons::styled_path(&e.path, (ICON * s * 1.5) as u32)
                    .ok()
                    .and_then(|b| to_pixmap(&b))
            })
            .collect();
        self.wallpaper = wallpaper_path()
            .and_then(|p| {
                icons::for_path(&p, self.mon.rect.width().max(self.mon.rect.height()) as u32).ok()
            })
            .and_then(|b| to_pixmap(&b));
        self.folders_stamp = stamps();
        self.selected = None;
        self.render();
    }

    fn cells(&self) -> Cells {
        let s = self.mon.scale();
        Cells {
            width: (96.0 * s) as i32,
            height: (92.0 * s) as i32,
        }
    }

    fn render(&mut self) {
        let m = self.mon;
        let s = m.scale();
        let (w, h) = (m.rect.width() as u32, m.rect.height() as u32);
        let Some(mut pm) = Pixmap::new(w, h) else {
            return;
        };
        pm.fill(tiny_skia::Color::from_rgba8(14, 14, 20, 255));
        if let Some(wp) = &self.wallpaper {
            // "Fill": scale to cover, centred.
            let scale = (w as f32 / wp.width() as f32).max(h as f32 / wp.height() as f32);
            let (dw, dh) = (wp.width() as f32 * scale, wp.height() as f32 * scale);
            pm.draw_pixmap(
                0,
                0,
                wp.as_ref(),
                &PixmapPaint {
                    quality: tiny_skia::FilterQuality::Bilinear,
                    ..PixmapPaint::default()
                },
                Transform::from_row(
                    scale,
                    0.0,
                    0.0,
                    scale,
                    (w as f32 - dw) / 2.0,
                    (h as f32 - dh) / 2.0,
                ),
                None,
            );
        }
        // Icons start below the menu bar and above the dock.
        let top = m.work.top - m.rect.top + (8.0 * s) as i32;
        let area = Rect::new(
            (8.0 * s) as i32,
            top,
            w as i32 - (8.0 * s) as i32,
            (m.work.bottom - m.rect.top) - (8.0 * s) as i32,
        );
        self.rects = desktop_icons::positions(self.entries.len(), area, self.cells());
        for (i, r) in self.rects.clone().iter().enumerate() {
            if self.selected == Some(i) {
                fill_round(
                    &mut pm,
                    Box2::new(
                        r.left as f32 / s + 4.0,
                        r.top as f32 / s + 2.0,
                        r.width() as f32 / s - 8.0,
                        r.height() as f32 / s - 4.0,
                    ),
                    8.0,
                    (255, 255, 255, 56),
                    s,
                );
            }
            if let Some(Some(icon)) = self.icons.get(i) {
                let size = ICON * s;
                let k = size / icon.width() as f32;
                pm.draw_pixmap(
                    0,
                    0,
                    icon.as_ref(),
                    &PixmapPaint {
                        quality: tiny_skia::FilterQuality::Bilinear,
                        ..PixmapPaint::default()
                    },
                    Transform::from_row(
                        k,
                        0.0,
                        0.0,
                        k,
                        (r.left as f32 + (r.width() as f32 - size) / 2.0).round(),
                        (r.top as f32 + 6.0 * s).round(),
                    ),
                    None,
                );
            }
            let label =
                self.fonts
                    .fit(&self.entries[i].label, 12.0 * s, r.width() as f32 - 8.0 * s);
            let tw = self.fonts.measure(&label, 12.0 * s);
            let y = r.top as f32 + (6.0 + ICON + 12.0) * s;
            // A soft shadow keeps the white label readable on a bright wallpaper.
            text_rgb(
                &mut pm,
                &mut self.fonts,
                &label,
                r.left as f32 + (r.width() as f32 - tw) / 2.0 + 1.0,
                y + 1.0,
                12.0 * s,
                (0, 0, 0, 160),
                r.width() as f32,
            );
            text_rgb(
                &mut pm,
                &mut self.fonts,
                &label,
                r.left as f32 + (r.width() as f32 - tw) / 2.0,
                y,
                12.0 * s,
                (255, 255, 255, 255),
                r.width() as f32,
            );
        }
        self.pixels.clear();
        self.pixels.extend_from_slice(pm.data());
        for px in self.pixels.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        self.window.unhide();
        if let Err(err) =
            self.window
                .present(m.rect.left, m.rect.top, w as i32, h as i32, &self.pixels)
        {
            warn!(error = %err, "could not draw the desktop");
        }
        self.window.send_to_bottom();
    }

    fn open(&self, i: usize) {
        if let Some(e) = self.entries.get(i) {
            info!(path = %e.path, "opening a desktop item");
            apps::shell_open_detached(e.path.clone());
        }
    }

    fn click(&mut self, x: i32, y: i32) {
        let hit = desktop_icons::hit(&self.rects, x, y);
        let now = self.started.elapsed().as_millis() as u64;
        if self.double.click(hit, now, 450) {
            if let Some(i) = hit {
                self.open(i);
            }
        }
        if self.selected != hit {
            self.selected = hit;
            self.render();
        }
    }

    fn right_click(&mut self, x: i32, y: i32) {
        let hit = desktop_icons::hit(&self.rects, x, y);
        self.selected = hit;
        self.render();
        let (sx, sy) = (self.mon.rect.left + x, self.mon.rect.top + y);
        match hit {
            Some(i) => {
                let entries = [
                    item("Open"),
                    MenuEntry::Separator,
                    item("Show in File Explorer"),
                    item("Properties"),
                    MenuEntry::Separator,
                    item("Move to Recycle Bin"),
                ];
                let Some(choice) =
                    menu::popup_placed(&self.window, &entries, sx, sy, Placement::BelowLeft)
                else {
                    return;
                };
                let path = self.entries[i].path.clone();
                match choice {
                    0 => self.open(i),
                    2 => {
                        let _ = std::process::Command::new("explorer.exe")
                            .arg(format!("/select,{path}"))
                            .spawn();
                    }
                    3 => verb(&path, "properties"),
                    5 => {
                        verb(&path, "delete");
                        self.reload();
                    }
                    _ => {}
                }
            }
            None => {
                let entries = [
                    item("New Folder"),
                    MenuEntry::Separator,
                    item("Refresh"),
                    MenuEntry::Separator,
                    item("Display Settings"),
                    item("Macoz Settings\u{2026}"),
                ];
                let Some(choice) =
                    menu::popup_placed(&self.window, &entries, sx, sy, Placement::BelowLeft)
                else {
                    return;
                };
                match choice {
                    0 => {
                        new_folder();
                        self.reload();
                    }
                    2 => self.reload(),
                    4 => apps::shell_open_detached("ms-settings:display".to_string()),
                    5 => {
                        macoz_core::paths::spawn_sibling("macoz-settings.exe", &[]);
                    }
                    _ => {}
                }
            }
        }
    }

    fn dropped(&mut self) {
        let files = layered::take_dropped_files();
        let Some(dest) = user_desktop() else { return };
        for f in files {
            let from = PathBuf::from(&f);
            let Some(name) = from.file_name() else {
                continue;
            };
            let to = unique(&dest, &name.to_string_lossy());
            let ok = if from.is_dir() {
                copy_dir(&from, &to)
            } else {
                std::fs::copy(&from, &to).is_ok()
            };
            info!(from = %f, ok, "file dropped on the desktop");
        }
        self.reload();
    }
}

fn item(text: &str) -> MenuEntry {
    MenuEntry::Item {
        text: text.into(),
        checked: false,
        enabled: true,
    }
}

/// A shell verb (`properties`, `delete`) on a path, through `ShellExecute`.
fn verb(path: &str, verb: &str) {
    let ps = format!(
        "Start-Process -FilePath '{}' -Verb {verb}",
        path.replace('\'', "''")
    );
    if verb == "delete" {
        // Move to the Recycle Bin, never a permanent delete.
        let script = format!(
            "Add-Type -AssemblyName Microsoft.VisualBasic; $p='{}'; if (Test-Path -LiteralPath $p -PathType Container) {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteDirectory($p,'OnlyErrorDialogs','SendToRecycleBin') }} else {{ [Microsoft.VisualBasic.FileIO.FileSystem]::DeleteFile($p,'OnlyErrorDialogs','SendToRecycleBin') }}",
            path.replace('\'', "''")
        );
        run_hidden_powershell(&script);
    } else {
        run_hidden_powershell(&ps);
    }
}

fn run_hidden_powershell(script: &str) {
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("powershell.exe")
        .args(["-NoProfile", "-WindowStyle", "Hidden", "-Command", script])
        .creation_flags(0x0800_0000)
        .spawn();
}

fn unique(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = match name.rsplit_once('.') {
        Some((s, e)) => (s.to_string(), format!(".{e}")),
        None => (name.to_string(), String::new()),
    };
    (2..)
        .map(|n| dir.join(format!("{stem} ({n}){ext}")))
        .find(|p| !p.exists())
        .expect("some name is free")
}

fn new_folder() {
    if let Some(dir) = user_desktop() {
        let _ = std::fs::create_dir(unique(&dir, "New folder"));
    }
}

fn copy_dir(from: &Path, to: &Path) -> bool {
    if std::fs::create_dir_all(to).is_err() {
        return false;
    }
    let Ok(read) = std::fs::read_dir(from) else {
        return false;
    };
    read.flatten().all(|e| {
        let (f, t) = (e.path(), to.join(e.file_name()));
        if f.is_dir() {
            copy_dir(&f, &t)
        } else {
            std::fs::copy(&f, &t).is_ok()
        }
    })
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("desktop")?;
    let _com = ComApartment::enter()?;
    let mut d = Desktop::new()?;
    d.window.set_timer(REFRESH_TIMER, 5000);
    info!(items = d.entries.len(), "desktop ready");
    while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Left,
                } => d.click(x, y),
                SurfaceEvent::Click {
                    x,
                    y,
                    button: Button::Right,
                } => d.right_click(x, y),
                SurfaceEvent::FilesDropped { .. } => d.dropped(),
                SurfaceEvent::Timer(REFRESH_TIMER) => {
                    // Cheap: two folder timestamps. The icons are re-read only when one changed.
                    if stamps() != d.folders_stamp {
                        d.reload();
                    }
                }
                SurfaceEvent::DisplayChanged | SurfaceEvent::DpiChanged(_) => d.reload(),
                SurfaceEvent::CloseRequested => return Ok(()),
                _ => {}
            }
        }
    }
    Ok(())
}
