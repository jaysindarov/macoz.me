//! `macoz-finder` — a Finder-style window for folders. Macoz draws the frame (traffic lights,
//! a frosted sidebar of favourites and locations, a toolbar with back/forward, the folder name,
//! view switcher and search); inside it is Windows' own file view (`IExplorerBrowser`), so
//! copying, renaming, dragging, right-click menus, cloud files and network drives all work as
//! they do in File Explorer. Usage: `macoz-finder [folder]` (the home folder by default).

#![forbid(unsafe_code)]
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use std::collections::HashMap;
use std::path::PathBuf;

use anyhow::Result;
use macoz_core::icon_art::{self, Art, FolderKind};
use macoz_core::logging;
use macoz_core::text::Fonts;
use macoz_ui::{fill_circle, line, rounded, text_rgb, Rgba};
use macoz_winapi::apps::ComApartment;
use macoz_winapi::finder_host::{FinderWindow, View, FINDER_THEME};
use macoz_winapi::layered::{self, SurfaceEvent};
use macoz_winapi::{dpi, monitor, tray, window_anim, wm};
use tiny_skia::{FillRule, Pixmap, PixmapPaint, Transform};
use tracing::{info, warn};

/// Logical sizes, as in Finder.
const SIDEBAR: f32 = 200.0;
const TOOLBAR: f32 = 52.0;
const ROW: f32 = 28.0;
const POLL_TIMER: usize = 1;

#[derive(Clone)]
struct Place {
    name: String,
    target: String,
    art: Art,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Hit {
    Light(usize),
    Back,
    Forward,
    View(View),
    Search,
    Place(usize),
}

struct App {
    win: FinderWindow,
    fonts: Fonts,
    favourites: Vec<Place>,
    locations: Vec<Place>,
    glyphs: HashMap<String, Pixmap>,
    title: String,
    path: String,
    view: View,
    hover: Option<Hit>,
    hits: Vec<(f32, f32, f32, f32, Hit)>,
}

fn home() -> PathBuf {
    std::env::var_os("USERPROFILE")
        .map(PathBuf::from)
        .unwrap_or_else(|| PathBuf::from("C:\\"))
}

fn places() -> (Vec<Place>, Vec<Place>) {
    let h = home();
    let fav = |name: &str, sub: &str, kind: FolderKind| Place {
        name: name.into(),
        target: h.join(sub).to_string_lossy().into_owned(),
        art: Art::Folder(kind),
    };
    let favourites = vec![
        Place {
            name: "Home".into(),
            target: h.to_string_lossy().into_owned(),
            art: Art::Folder(FolderKind::Plain),
        },
        fav("Desktop", "Desktop", FolderKind::Desktop),
        fav("Documents", "Documents", FolderKind::Documents),
        fav("Downloads", "Downloads", FolderKind::Downloads),
        fav("Pictures", "Pictures", FolderKind::Pictures),
        fav("Music", "Music", FolderKind::Music),
        fav("Videos", "Videos", FolderKind::Videos),
    ];
    let mut locations = vec![Place {
        name: "This PC".into(),
        target: "shell:MyComputerFolder".into(),
        art: Art::Files,
    }];
    for letter in b'C'..=b'Z' {
        let root = format!("{}:\\", letter as char);
        if std::path::Path::new(&root).exists() {
            locations.push(Place {
                name: format!("Disk ({}:)", letter as char),
                target: root,
                art: Art::Folder(FolderKind::Plain),
            });
        }
    }
    locations.push(Place {
        name: "Trash".into(),
        target: "shell:RecycleBinFolder".into(),
        art: Art::Trash { full: false },
    });
    (favourites, locations)
}

fn premultiplied(a: &icon_art::Rgba) -> Option<Pixmap> {
    let mut data = a.data.clone();
    for px in data.chunks_exact_mut(4) {
        let al = px[3] as u32;
        for c in &mut px[..3] {
            *c = (*c as u32 * al / 255) as u8;
        }
    }
    Pixmap::from_vec(data, tiny_skia::IntSize::from_wh(a.width, a.height)?)
}

impl App {
    fn scale(&self) -> f32 {
        self.win.dpi() as f32 / 96.0
    }

    fn all_places(&self) -> impl Iterator<Item = &Place> {
        self.favourites.iter().chain(self.locations.iter())
    }

    fn glyph(&mut self, art: Art, px: u32) -> Option<&Pixmap> {
        let key = format!("{art:?}{px}");
        if !self.glyphs.contains_key(&key) {
            let pm = icon_art::render(art, px).and_then(|a| premultiplied(&a))?;
            self.glyphs.insert(key.clone(), pm);
        }
        self.glyphs.get(&key)
    }

    /// Lay out the file view and tell Windows which parts of the toolbar are controls.
    fn relayout(&mut self) {
        let s = self.scale();
        let (w, h) = self.win.size();
        self.win.set_sidebar((SIDEBAR * s) as i32);
        self.win
            .place_view((SIDEBAR * s) as i32, (TOOLBAR * s) as i32, w, h);
        self.render();
        let controls: Vec<_> = self
            .hits
            .iter()
            .filter(|h| h.1 * s < TOOLBAR * s)
            .map(|&(x, y, hw, hh, _)| {
                (
                    (x * s) as i32,
                    (y * s) as i32,
                    ((x + hw) * s) as i32,
                    ((y + hh) * s) as i32,
                )
            })
            .collect();
        self.win.set_caption((TOOLBAR * s) as i32, &controls);
    }

    fn render(&mut self) {
        let s = self.scale();
        let (w, h) = self.win.size();
        if w <= 0 || h <= 0 {
            return;
        }
        let Some(mut pm) = Pixmap::new(w as u32, h as u32) else {
            return;
        };
        let light = wm::system_prefers_light();
        let active = self.win.is_foreground();
        let ink: Rgba = if light {
            (30, 30, 32, 255)
        } else {
            (236, 236, 240, 255)
        };
        let soft: Rgba = if light {
            (110, 110, 116, 255)
        } else {
            (150, 150, 156, 255)
        };
        self.hits.clear();
        let fill = |pm: &mut Pixmap, x: f32, y: f32, ww: f32, hh: f32, r: f32, c: Rgba| {
            if let Some(p) = rounded(x * s, y * s, ww * s, hh * s, r * s) {
                pm.fill_path(
                    &p,
                    &macoz_ui::paint(c),
                    FillRule::Winding,
                    Transform::identity(),
                    None,
                );
            }
        };
        let (lw, lh) = (w as f32 / s, h as f32 / s);
        // Sidebar: translucent over Windows' live acrylic, so the desktop shows through.
        let side: Rgba = if light {
            (236, 236, 240, 120)
        } else {
            (24, 24, 28, 120)
        };
        fill(&mut pm, 0.0, 0.0, SIDEBAR, lh, 0.0, side);
        // Toolbar: solid, the colour of the file view under it, so they read as one.
        let bar: Rgba = if light {
            (251, 251, 252, 255)
        } else {
            (32, 32, 34, 255)
        };
        // Toolbar and the area under the file view, one colour: the view draws its items over it.
        fill(&mut pm, SIDEBAR, 0.0, lw - SIDEBAR, lh, 0.0, bar);
        let hair: Rgba = if light { (0, 0, 0, 30) } else { (0, 0, 0, 150) };
        fill(
            &mut pm,
            SIDEBAR,
            TOOLBAR - 1.0,
            lw - SIDEBAR,
            1.0,
            0.0,
            hair,
        );
        fill(&mut pm, SIDEBAR - 1.0, 0.0, 1.0, lh, 0.0, hair);

        // Traffic lights: coloured when the window is in front, grey when not, as on macOS.
        let colours: [Rgba; 3] = [(255, 95, 87, 255), (254, 188, 46, 255), (40, 200, 64, 255)];
        let hover_group = matches!(self.hover, Some(Hit::Light(_)));
        for (i, c) in colours.iter().enumerate() {
            let (cx, cy) = (20.0 + i as f32 * 20.0, 22.0);
            let c = if active || hover_group {
                *c
            } else if light {
                (205, 205, 208, 255)
            } else {
                (80, 80, 84, 255)
            };
            fill_circle(&mut pm, cx * s, cy * s, 6.0 * s, c);
            if hover_group {
                let k: Rgba = (60, 20, 10, 200);
                let a = 2.6 * s;
                let (x, y) = (cx * s, cy * s);
                match i {
                    0 => {
                        line(&mut pm, &[(x - a, y - a), (x + a, y + a)], k, 1.2 * s);
                        line(&mut pm, &[(x - a, y + a), (x + a, y - a)], k, 1.2 * s);
                    }
                    1 => line(&mut pm, &[(x - a, y), (x + a, y)], k, 1.3 * s),
                    _ => {
                        line(&mut pm, &[(x - a, y + a), (x + a, y - a)], k, 1.2 * s);
                    }
                }
            }
            self.hits
                .push((cx - 9.0, cy - 9.0, 18.0, 18.0, Hit::Light(i)));
        }

        // Sidebar sections.
        let mut y = TOOLBAR + 6.0;
        let selected = self.path.to_ascii_lowercase();
        for (section, list) in [
            ("Favourites", self.favourites.clone()),
            ("Locations", self.locations.clone()),
        ] {
            text_rgb(
                &mut pm,
                &mut self.fonts,
                section,
                18.0 * s,
                (y + 10.0) * s,
                11.0 * s,
                soft,
                160.0 * s,
            );
            y += 22.0;
            for (i, p) in list.iter().enumerate() {
                let index = if section == "Favourites" {
                    i
                } else {
                    self.favourites.len() + i
                };
                let here = p.target.to_ascii_lowercase() == selected
                    || (p.target.starts_with("shell:") && self.title.eq_ignore_ascii_case(&p.name));
                if here {
                    fill(
                        &mut pm,
                        8.0,
                        y,
                        SIDEBAR - 16.0,
                        ROW - 2.0,
                        6.0,
                        if light {
                            (0, 0, 0, 22)
                        } else {
                            (255, 255, 255, 30)
                        },
                    );
                } else if self.hover == Some(Hit::Place(index)) {
                    fill(
                        &mut pm,
                        8.0,
                        y,
                        SIDEBAR - 16.0,
                        ROW - 2.0,
                        6.0,
                        if light {
                            (0, 0, 0, 10)
                        } else {
                            (255, 255, 255, 14)
                        },
                    );
                }
                let gpx = (18.0 * s) as u32;
                if let Some(g) = self.glyph(p.art, gpx).cloned() {
                    pm.draw_pixmap(
                        (18.0 * s) as i32,
                        ((y + (ROW - 2.0) / 2.0) * s - g.height() as f32 / 2.0) as i32,
                        g.as_ref(),
                        &PixmapPaint::default(),
                        Transform::identity(),
                        None,
                    );
                }
                text_rgb(
                    &mut pm,
                    &mut self.fonts,
                    &p.name,
                    44.0 * s,
                    (y + (ROW - 2.0) / 2.0) * s,
                    13.0 * s,
                    ink,
                    (SIDEBAR - 56.0) * s,
                );
                self.hits
                    .push((8.0, y, SIDEBAR - 16.0, ROW - 2.0, Hit::Place(index)));
                y += ROW;
            }
            y += 10.0;
        }

        // Toolbar: back and forward, the folder's name, view buttons and search.
        let x0 = SIDEBAR + 14.0;
        for (i, hit) in [Hit::Back, Hit::Forward].into_iter().enumerate() {
            let bx = x0 + i as f32 * 32.0;
            if self.hover == Some(hit) {
                fill(
                    &mut pm,
                    bx,
                    12.0,
                    28.0,
                    28.0,
                    6.0,
                    if light {
                        (0, 0, 0, 14)
                    } else {
                        (255, 255, 255, 20)
                    },
                );
            }
            let (cx, cy, d) = ((bx + 14.0) * s, 26.0 * s, 4.5 * s);
            let pts = if i == 0 {
                [
                    (cx + d * 0.5, cy - d),
                    (cx - d * 0.6, cy),
                    (cx + d * 0.5, cy + d),
                ]
            } else {
                [
                    (cx - d * 0.5, cy - d),
                    (cx + d * 0.6, cy),
                    (cx - d * 0.5, cy + d),
                ]
            };
            line(&mut pm, &pts, ink, 2.0 * s);
            self.hits.push((bx, 12.0, 28.0, 28.0, hit));
        }
        let title = self.title.clone();
        let title_x = x0 + 72.0;
        let max_title = (lw - title_x - 300.0).max(60.0);
        text_rgb(
            &mut pm,
            &mut self.fonts,
            &title,
            title_x * s,
            26.0 * s,
            15.0 * s,
            ink,
            max_title * s,
        );
        text_rgb(
            &mut pm,
            &mut self.fonts,
            &title,
            title_x * s + 0.6 * s,
            26.0 * s,
            15.0 * s,
            ink,
            max_title * s,
        );

        // Search field (opens Spotlight), right-aligned.
        let sw = 170.0;
        let sx = lw - sw - 14.0;
        fill(
            &mut pm,
            sx,
            13.0,
            sw,
            26.0,
            7.0,
            if light {
                (0, 0, 0, 14)
            } else {
                (255, 255, 255, 20)
            },
        );
        let (mx, my) = ((sx + 16.0) * s, 26.0 * s);
        if let Some(p) = rounded(mx - 4.5 * s, my - 4.5 * s, 9.0 * s, 9.0 * s, 4.5 * s) {
            pm.stroke_path(
                &p,
                &macoz_ui::paint(soft),
                &macoz_ui::stroke(1.6 * s),
                Transform::identity(),
                None,
            );
        }
        line(
            &mut pm,
            &[(mx + 3.5 * s, my + 3.5 * s), (mx + 7.0 * s, my + 7.0 * s)],
            soft,
            1.6 * s,
        );
        text_rgb(
            &mut pm,
            &mut self.fonts,
            "Search",
            (sx + 30.0) * s,
            26.0 * s,
            13.0 * s,
            soft,
            (sw - 36.0) * s,
        );
        self.hits.push((sx, 13.0, sw, 26.0, Hit::Search));

        // View switcher: icons, list, columns.
        let vx = sx - 14.0 - 3.0 * 30.0;
        fill(
            &mut pm,
            vx,
            13.0,
            90.0,
            26.0,
            7.0,
            if light {
                (0, 0, 0, 10)
            } else {
                (255, 255, 255, 14)
            },
        );
        for (i, v) in [View::Icons, View::List, View::Columns]
            .into_iter()
            .enumerate()
        {
            let bx = vx + i as f32 * 30.0;
            if self.view == v {
                fill(
                    &mut pm,
                    bx + 2.0,
                    15.0,
                    26.0,
                    22.0,
                    5.0,
                    if light {
                        (255, 255, 255, 255)
                    } else {
                        (255, 255, 255, 40)
                    },
                );
            }
            let (cx, cy) = ((bx + 15.0) * s, 26.0 * s);
            match v {
                View::Icons => {
                    for (dx, dy) in [(-3.5, -3.5), (3.5, -3.5), (-3.5, 3.5), (3.5, 3.5)] {
                        if let Some(p) = rounded(
                            cx + (dx - 2.5) * s,
                            cy + (dy - 2.5) * s,
                            5.0 * s,
                            5.0 * s,
                            1.2 * s,
                        ) {
                            pm.fill_path(
                                &p,
                                &macoz_ui::paint(ink),
                                FillRule::Winding,
                                Transform::identity(),
                                None,
                            );
                        }
                    }
                }
                View::List => {
                    for dy in [-4.0, 0.0, 4.0] {
                        line(
                            &mut pm,
                            &[(cx - 6.0 * s, cy + dy * s), (cx + 6.0 * s, cy + dy * s)],
                            ink,
                            1.5 * s,
                        );
                    }
                }
                View::Columns => {
                    if let Some(p) =
                        rounded(cx - 7.0 * s, cy - 5.5 * s, 14.0 * s, 11.0 * s, 2.0 * s)
                    {
                        pm.stroke_path(
                            &p,
                            &macoz_ui::paint(ink),
                            &macoz_ui::stroke(1.4 * s),
                            Transform::identity(),
                            None,
                        );
                    }
                    line(
                        &mut pm,
                        &[(cx - 2.0 * s, cy - 5.5 * s), (cx - 2.0 * s, cy + 5.5 * s)],
                        ink,
                        1.2 * s,
                    );
                    line(
                        &mut pm,
                        &[(cx + 2.5 * s, cy - 5.5 * s), (cx + 2.5 * s, cy + 5.5 * s)],
                        ink,
                        1.2 * s,
                    );
                }
            }
            self.hits.push((bx, 13.0, 30.0, 26.0, Hit::View(v)));
        }

        let mut bgra = pm.data().to_vec();
        for px in bgra.chunks_exact_mut(4) {
            px.swap(0, 2);
        }
        self.win.present(w, h, &bgra);
    }

    fn hit_at(&self, x: i32, y: i32) -> Option<Hit> {
        let s = self.scale();
        let (x, y) = (x as f32 / s, y as f32 / s);
        self.hits
            .iter()
            .find(|&&(hx, hy, hw, hh, _)| x >= hx && x < hx + hw && y >= hy && y < hy + hh)
            .map(|h| h.4)
    }

    fn act(&mut self, hit: Hit) -> bool {
        match hit {
            Hit::Light(0) => {
                window_anim::close(self.win.id(), || {});
                return false;
            }
            Hit::Light(1) => window_anim::minimize(self.win.id(), None, || {}),
            Hit::Light(_) => window_anim::zoom(self.win.id(), || {}),
            Hit::Back => self.win.go(-1),
            Hit::Forward => self.win.go(1),
            Hit::View(v) => {
                self.view = v;
                self.win.set_view(v);
            }
            Hit::Search => {
                layered::post_to_surface(
                    macoz_core::ipc::SPOTLIGHT_WINDOW_CLASS,
                    macoz_core::ipc::SPOTLIGHT_OPEN_SEARCH,
                );
            }
            Hit::Place(i) => {
                if let Some(p) = self.all_places().nth(i).cloned() {
                    if let Err(err) = self.win.browse(&p.target) {
                        warn!(error = %err, "could not open the place");
                    }
                    self.win.set_view(self.view);
                }
            }
        }
        self.poll();
        true
    }

    /// Follow the folder on show (it changes from inside the view too: double-clicks, typing).
    fn poll(&mut self) {
        if let Some((name, path)) = self.win.current() {
            if name != self.title || path != self.path {
                // A new folder means a new view window: give it the dark look again.
                self.win.dark_items(!wm::system_prefers_light());
                self.win.set_title(&name);
                self.title = name;
                self.path = path;
                self.render();
            }
        }
    }
}

fn main() -> Result<()> {
    dpi::enable_per_monitor_awareness();
    let _log = logging::init("finder")?;
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        tracing::error!(panic = %info, "PANIC in macoz-finder");
        default_hook(info);
    }));
    let _com = ComApartment::enter()?;
    let start = std::env::args()
        .nth(1)
        .unwrap_or_else(|| home().to_string_lossy().into_owned());
    let m = monitor::primary()?;
    let s = m.scale();
    let (w, h) = ((1060.0 * s) as i32, (660.0 * s) as i32);
    let (x, y) = (
        m.rect.left + (m.rect.width() - w) / 2,
        m.rect.top + (m.rect.height() - h) / 2,
    );
    let win = FinderWindow::create("Finder", x, y, w, h, &start)?;
    let (favourites, locations) = places();
    let mut app = App {
        win,
        fonts: Fonts::load_system(),
        favourites,
        locations,
        glyphs: HashMap::new(),
        title: String::new(),
        path: String::new(),
        view: View::Icons,
        hover: None,
        hits: Vec::new(),
    };
    app.win.set_view(View::Icons);
    app.poll();
    app.relayout();
    app.win.show();
    app.win.set_timer(POLL_TIMER, 300);
    info!(folder = %start, "Finder window open");
    let mut pressed: Option<Hit> = None;
    let mut ticks = 0u32;
    while tray::pump_one() {
        for event in layered::drain_events() {
            match event {
                SurfaceEvent::Resized { .. } => app.relayout(),
                SurfaceEvent::Timer(POLL_TIMER) => {
                    // The view finishes building after the window shows: colour it again then.
                    if ticks < 8 {
                        ticks += 1;
                        app.win.dark_items(!wm::system_prefers_light());
                    }
                    app.poll()
                }
                SurfaceEvent::AppMessage(FINDER_THEME) => app.render(),
                SurfaceEvent::AppMessage(_) => app.render(),
                SurfaceEvent::PointerMove { x, y } => {
                    let h = app.hit_at(x, y);
                    if h != app.hover {
                        app.hover = h;
                        app.render();
                    }
                }
                SurfaceEvent::PointerDown { x, y } => pressed = app.hit_at(x, y),
                SurfaceEvent::Click { x, y, .. } => {
                    let h = app.hit_at(x, y);
                    if let (Some(h), true) = (h, h == pressed) {
                        if !app.act(h) {
                            app.win.destroy();
                            return Ok(());
                        }
                    }
                    pressed = None;
                }
                SurfaceEvent::CloseRequested => {
                    info!("close requested");
                    app.win.destroy();
                    return Ok(());
                }
                _ => {}
            }
        }
    }
    info!("message loop ended");
    Ok(())
}
