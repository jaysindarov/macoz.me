//! Painting the settings window and remembering where things are for the pointer.

use macoz_core::panels::Box2;
use macoz_core::settings_model::{Kind, Page, Setting};
use macoz_ui::{fill_circle, fill_round, line, rounded, text_rgb, Rgba};
use macoz_winapi::monitor::Monitor;
use tiny_skia::{Pixmap, Transform};

use crate::{App, Mode};
use macoz_core::settings_ui::{self as model, wrap, Action, Block};

pub const TITLE_BAR: f32 = 44.0;
const SIDEBAR: f32 = 210.0;
const MARGIN: f32 = 28.0;
const BOTTOM_BAR: f32 = 76.0;
pub const WIDTH: f32 = 900.0;
pub const HEIGHT: f32 = 640.0;

#[derive(Clone, Copy)]
pub struct Palette {
    pub bg: Rgba,
    pub side: Rgba,
    pub row: Rgba,
    pub text: Rgba,
    pub dim: Rgba,
    pub accent: Rgba,
    pub on_accent: Rgba,
    pub ring: Rgba,
    pub danger: Rgba,
    pub track: Rgba,
    pub edge: Rgba,
}

impl Palette {
    pub fn dark() -> Self {
        Self {
            bg: (30, 30, 34, 252),
            side: (24, 24, 28, 252),
            row: (255, 255, 255, 14),
            text: (245, 245, 247, 255),
            dim: (160, 160, 170, 255),
            accent: (10, 132, 255, 255),
            on_accent: (255, 255, 255, 255),
            ring: (255, 255, 255, 200),
            danger: (255, 69, 58, 255),
            track: (120, 120, 128, 150),
            edge: (255, 255, 255, 30),
        }
    }

    pub fn light() -> Self {
        Self {
            bg: (246, 246, 248, 252),
            side: (234, 234, 238, 252),
            row: (255, 255, 255, 255),
            text: (28, 28, 30, 255),
            dim: (110, 110, 118, 255),
            accent: (0, 106, 230, 255),
            on_accent: (255, 255, 255, 255),
            ring: (0, 0, 0, 200),
            danger: (215, 40, 30, 255),
            track: (190, 190, 196, 255),
            edge: (0, 0, 0, 30),
        }
    }

    /// Windows' high-contrast mode: opaque black and white, a yellow focus ring, no subtle greys.
    pub fn high_contrast() -> Self {
        Self {
            bg: (0, 0, 0, 255),
            side: (0, 0, 0, 255),
            row: (0, 0, 0, 255),
            text: (255, 255, 255, 255),
            dim: (255, 255, 255, 255),
            accent: (255, 255, 0, 255),
            on_accent: (0, 0, 0, 255),
            ring: (255, 255, 0, 255),
            danger: (255, 255, 0, 255),
            track: (255, 255, 255, 255),
            edge: (255, 255, 255, 255),
        }
    }
}

/// A clickable area, in physical pixels.
#[derive(Clone, Copy, Debug)]
pub struct Hit {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
    pub action: Action,
    /// 0 = the control itself, 1 = its left/minus half, 2 = its right/plus half.
    pub sub: u8,
    pub block: Option<usize>,
}

impl Hit {
    pub fn contains(&self, px: f32, py: f32) -> bool {
        px >= self.x && px < self.x + self.w && py >= self.y && py < self.y + self.h
    }
}

pub fn window_size(scale: f32, mon: &Monitor) -> (i32, i32) {
    let w = (WIDTH * scale).min(mon.rect.width() as f32 * 0.94);
    let h = (HEIGHT * scale).min(mon.rect.height() as f32 * 0.92);
    (w as i32, h as i32)
}

fn logical_size(app: &App) -> (f32, f32) {
    let mon = macoz_winapi::monitor::primary().ok();
    match mon {
        Some(m) => {
            let (w, h) = window_size(app.scale, &m);
            (w as f32 / app.scale, h as f32 / app.scale)
        }
        None => (WIDTH, HEIGHT),
    }
}

fn content_x(app: &App) -> (f32, f32) {
    let (w, _) = logical_size(app);
    match app.mode {
        Mode::Settings => (SIDEBAR + MARGIN, w - MARGIN),
        Mode::Onboarding(_) => (70.0, w - 70.0),
    }
}

/// Height of the scrolling area in logical pixels.
pub fn content_height(app: &App) -> f32 {
    let (_, h) = logical_size(app);
    let bottom = match app.mode {
        Mode::Settings => 16.0,
        Mode::Onboarding(_) => BOTTOM_BAR,
    };
    h - TITLE_BAR - 8.0 - bottom
}

fn body_lines(app: &mut App, key: &'static str) -> Vec<String> {
    let (x0, x1) = content_x(app);
    let s = app.scale;
    let text = app.t(key);
    let fonts = &mut app.fonts;
    wrap(text, (x1 - x0) * s, |t| fonts.measure(t, 14.0 * s))
}

fn block_height(app: &mut App, b: &Block) -> f32 {
    match b {
        Block::Body(k) => {
            let n = body_lines(app, k).len().max(1);
            b.height(n)
        }
        _ => b.height(0),
    }
}

/// Where block `index` starts (logical, unscrolled) and how tall it is.
pub fn block_top(app: &mut App, blocks: &[Block], index: usize) -> (f32, f32) {
    let mut y = 0.0;
    for (i, b) in blocks.iter().enumerate() {
        let h = block_height(app, b);
        if i == index {
            return (y, h);
        }
        y += h;
    }
    (y, 0.0)
}

pub fn max_scroll(app: &mut App) -> f32 {
    let blocks = app.blocks();
    let total: f32 = blocks.iter().map(|b| block_height(app, b)).sum();
    (total - content_height(app)).max(0.0)
}

fn r(x: f32, y: f32, w: f32, h: f32) -> Box2 {
    Box2::new(x, y, w, h)
}

fn push(app: &mut App, b: Box2, action: Action, sub: u8, block: Option<usize>) {
    let s = app.scale;
    app.hits.push(Hit {
        x: b.x * s,
        y: b.y * s,
        w: b.w * s,
        h: b.h * s,
        action,
        sub,
        block,
    });
}

#[allow(clippy::too_many_arguments)]
fn label(app: &mut App, pm: &mut Pixmap, t: &str, x: f32, cy: f32, size: f32, c: Rgba, max_w: f32) {
    let s = app.scale;
    text_rgb(pm, &mut app.fonts, t, x * s, cy * s, size * s, c, max_w * s);
}

#[allow(clippy::too_many_arguments)]
fn centred(
    app: &mut App,
    pm: &mut Pixmap,
    t: &str,
    cx: f32,
    cy: f32,
    size: f32,
    c: Rgba,
    max_w: f32,
) {
    let s = app.scale;
    let shown = app.fonts.fit(t, size * s, max_w * s);
    let w = app.fonts.measure(&shown, size * s);
    text_rgb(
        pm,
        &mut app.fonts,
        &shown,
        cx * s - w / 2.0,
        cy * s,
        size * s,
        c,
        max_w * s + 8.0,
    );
}

fn ring(pm: &mut Pixmap, b: Box2, radius: f32, c: Rgba, s: f32) {
    if let Some(p) = rounded(
        b.x * s - 2.0 * s,
        b.y * s - 2.0 * s,
        b.w * s + 4.0 * s,
        b.h * s + 4.0 * s,
        radius * s,
    ) {
        pm.stroke_path(
            &p,
            &macoz_ui::paint(c),
            &macoz_ui::stroke(2.0 * s),
            Transform::identity(),
            None,
        );
    }
}

pub fn render(app: &mut App) {
    let s = app.scale;
    let Ok(mon) = macoz_winapi::monitor::primary() else {
        return;
    };
    let (pw, ph) = window_size(s, &mon);
    let Some(mut pm) = Pixmap::new(pw as u32, ph as u32) else {
        return;
    };
    let (lw, lh) = (pw as f32 / s, ph as f32 / s);
    let pal = app.palette;
    app.hits.clear();

    fill_round(&mut pm, r(0.0, 0.0, lw, lh), 14.0, pal.bg, s);
    if matches!(app.mode, Mode::Settings) {
        // Sidebar: a rounded left panel.
        fill_round(&mut pm, r(0.0, 0.0, SIDEBAR, lh), 14.0, pal.side, s);
        fill_round(&mut pm, r(SIDEBAR - 20.0, 0.0, 20.0, lh), 0.0, pal.side, s);
    }

    // Content, scrolled; the bars are painted over its ends afterwards.
    let blocks = app.blocks();
    let order = model::focus_order(&blocks);
    let focused_block = order
        .get(app.focus.min(order.len().saturating_sub(1)))
        .copied();
    let (x0, x1) = content_x(app);
    let top = TITLE_BAR + 8.0;
    let mut y = top - app.scroll;
    for (bi, b) in blocks.iter().enumerate() {
        let h = block_height(app, b);
        let box_ = r(x0, y, x1 - x0, h);
        let visible = y + h > top - 1.0 && y < top + content_height(app) + 1.0;
        if visible {
            draw_block(app, &mut pm, b, bi, box_, focused_block == Some(bi));
        }
        y += h;
    }

    // Title bar.
    fill_round(&mut pm, r(0.0, 0.0, lw, TITLE_BAR), 14.0, pal.bg, s);
    fill_round(&mut pm, r(0.0, 20.0, lw, TITLE_BAR - 20.0), 0.0, pal.bg, s);
    if matches!(app.mode, Mode::Settings) {
        fill_round(&mut pm, r(0.0, 0.0, SIDEBAR, TITLE_BAR), 14.0, pal.side, s);
        fill_round(
            &mut pm,
            r(0.0, 20.0, SIDEBAR, TITLE_BAR - 20.0),
            0.0,
            pal.side,
            s,
        );
    }
    let title = app.t("app.title");
    label(
        app,
        &mut pm,
        title,
        22.0,
        TITLE_BAR / 2.0,
        14.0,
        pal.dim,
        180.0,
    );
    // Close button.
    let cb = r(lw - 40.0, 8.0, 28.0, 28.0);
    fill_circle(
        &mut pm,
        (cb.x + 14.0) * s,
        (cb.y + 14.0) * s,
        11.0 * s,
        pal.row,
    );
    line(
        &mut pm,
        &[
            ((cb.x + 9.0) * s, (cb.y + 9.0) * s),
            ((cb.x + 19.0) * s, (cb.y + 19.0) * s),
        ],
        pal.text,
        1.6 * s,
    );
    line(
        &mut pm,
        &[
            ((cb.x + 19.0) * s, (cb.y + 9.0) * s),
            ((cb.x + 9.0) * s, (cb.y + 19.0) * s),
        ],
        pal.text,
        1.6 * s,
    );
    push(app, cb, Action::Close, 0, None);

    match app.mode {
        Mode::Settings => draw_sidebar(app, &mut pm, lh),
        Mode::Onboarding(step) => draw_bottom_bar(app, &mut pm, step, lw, lh),
    }

    if let Some(msg) = app.toast.clone() {
        let w = (app.fonts.measure(&msg, 13.0 * s) / s + 36.0).min(lw - 40.0);
        let tb = r((lw - w) / 2.0, lh - 64.0, w, 36.0);
        fill_round(&mut pm, tb, 18.0, (20, 20, 22, 240), s);
        centred(
            app,
            &mut pm,
            &msg,
            tb.x + w / 2.0,
            tb.y + 18.0,
            13.0,
            (255, 255, 255, 255),
            w - 24.0,
        );
    }

    macoz_winapi_present(app, &pm, pw, ph);
    publish_accessibility(app);
}

/// Hand the screen reader the list of what is on screen: one element per control, named with
/// its state (a switch reads "Macoz cursors, on").
fn publish_accessibility(app: &mut App) {
    use macoz_winapi::uia::{Node, Role};
    let order = model::focus_order(&app.blocks());
    let focused_block = order
        .get(app.focus.min(order.len().saturating_sub(1)))
        .copied();
    let mut nodes: Vec<Node> = Vec::new();
    let mut seen: Vec<usize> = Vec::new();
    let hits = app.hits.clone();
    for h in hits {
        if let Some(b) = h.block {
            if let Some(at) = seen.iter().position(|s| *s == b) {
                // The same control's other halves: grow its rectangle.
                let n = &mut nodes[at];
                n.rect.0 = n.rect.0.min(app.pos.0 + h.x as i32);
                n.rect.1 = n.rect.1.min(app.pos.1 + h.y as i32);
                n.rect.2 = n.rect.2.max(app.pos.0 + (h.x + h.w) as i32);
                n.rect.3 = n.rect.3.max(app.pos.1 + (h.y + h.h) as i32);
                continue;
            }
        }
        let (name, role) = match h.action {
            Action::Go(p) => (app.t(p.label()).to_string(), Role::TabItem),
            Action::Close => (app.t("ui.close").to_string(), Role::Button),
            Action::Field(i) => {
                let fld = model::field(i);
                let value = match macoz_core::settings_model::get(&app.config, fld.path) {
                    Setting::Bool(b) => app.t(if b { "ui.on" } else { "ui.off" }).to_string(),
                    Setting::Int(n) => n.to_string(),
                    Setting::Text(t) => match fld.kind {
                        Kind::Choice(opts) => opts
                            .iter()
                            .find(|(v, _)| *v == t)
                            .map_or(t.clone(), |(_, k)| app.t(k).to_string()),
                        _ => t,
                    },
                    Setting::Unset => String::new(),
                };
                let role = match fld.kind {
                    Kind::Toggle => Role::CheckBox,
                    Kind::Choice(_) => Role::ComboBox,
                    Kind::Number { .. } => Role::Spinner,
                    _ => Role::Edit,
                };
                (format!("{}, {}", app.t(fld.label), value), role)
            }
            Action::ResetPage => (app.t("ui.reset_page").to_string(), Role::Button),
            Action::Restore => (app.t("restore.button").to_string(), Role::Button),
            Action::FullShell => (app.t("fullshell.button").to_string(), Role::Button),
            Action::Next => (app.t("ui.next").to_string(), Role::Button),
            Action::Back => (app.t("ui.back").to_string(), Role::Button),
            Action::Finish => (app.t("ui.done").to_string(), Role::Button),
            Action::OpenNotifications => {
                (app.t("onb.open_notifications").to_string(), Role::Button)
            }
        };
        let focused = h.block.is_some() && h.block == focused_block;
        nodes.push(Node {
            name,
            role,
            rect: (
                app.pos.0 + h.x as i32,
                app.pos.1 + h.y as i32,
                app.pos.0 + (h.x + h.w) as i32,
                app.pos.1 + (h.y + h.h) as i32,
            ),
            focused,
            focusable: true,
        });
        if let Some(b) = h.block {
            seen.push(b);
        } else {
            seen.push(usize::MAX - nodes.len());
        }
    }
    // Headings and body text, so a reader can walk the page top to bottom.
    if let Ok(mut t) = app.ui.lock() {
        t.title = app.t("app.title").to_string();
        t.nodes = nodes;
    }
}

fn macoz_winapi_present(app: &mut App, pm: &Pixmap, pw: i32, ph: i32) {
    app.pixels.clear();
    app.pixels.extend_from_slice(pm.data());
    for px in app.pixels.chunks_exact_mut(4) {
        px.swap(0, 2);
    }
    if let Err(err) = app
        .window
        .present(app.pos.0, app.pos.1, pw, ph, &app.pixels)
    {
        tracing::warn!(error = %err, "could not draw the settings window");
    }
}

fn draw_sidebar(app: &mut App, pm: &mut Pixmap, _lh: f32) {
    let pal = app.palette;
    let mut y = TITLE_BAR + 8.0;
    for page in Page::ALL {
        let b = r(12.0, y, SIDEBAR - 24.0, 36.0);
        let current = app.page == page;
        if current {
            fill_round(pm, b, 8.0, pal.accent, app.scale);
        }
        let text = app.t(page.label());
        let c = if current { pal.on_accent } else { pal.text };
        label(app, pm, text, b.x + 14.0, b.y + 18.0, 14.0, c, b.w - 24.0);
        push(app, b, Action::Go(page), 0, None);
        y += 40.0;
    }
}

fn draw_bottom_bar(app: &mut App, pm: &mut Pixmap, step: usize, lw: f32, lh: f32) {
    let pal = app.palette;
    let s = app.scale;
    let cy = lh - BOTTOM_BAR / 2.0;
    // Dots.
    for i in 0..model::ONBOARDING_STEPS {
        let c = if i == step { pal.accent } else { pal.track };
        fill_circle(
            pm,
            (lw / 2.0 - 40.0 + i as f32 * 20.0) * s,
            cy * s,
            4.5 * s,
            c,
        );
    }
    if step > 0 {
        let b = r(70.0, cy - 20.0, 110.0, 40.0);
        fill_round(pm, b, 10.0, pal.row, s);
        ring_edge(pm, b, 10.0, pal.edge, s);
        let t = app.t("ui.back");
        centred(app, pm, t, b.x + b.w / 2.0, cy, 14.0, pal.text, b.w - 16.0);
        push(app, b, Action::Back, 0, None);
    }
    let last = step + 1 == model::ONBOARDING_STEPS;
    let b = r(lw - 70.0 - 120.0, cy - 20.0, 120.0, 40.0);
    fill_round(pm, b, 10.0, pal.accent, s);
    let t = app.t(if last { "ui.done" } else { "ui.next" });
    centred(
        app,
        pm,
        t,
        b.x + b.w / 2.0,
        cy,
        14.0,
        pal.on_accent,
        b.w - 16.0,
    );
    push(
        app,
        b,
        if last { Action::Finish } else { Action::Next },
        0,
        None,
    );
}

fn ring_edge(pm: &mut Pixmap, b: Box2, radius: f32, c: Rgba, s: f32) {
    if let Some(p) = rounded(b.x * s, b.y * s, b.w * s, b.h * s, radius * s) {
        pm.stroke_path(
            &p,
            &macoz_ui::paint(c),
            &macoz_ui::stroke(1.0 * s),
            Transform::identity(),
            None,
        );
    }
}

fn draw_block(app: &mut App, pm: &mut Pixmap, b: &Block, bi: usize, bx: Box2, focused: bool) {
    let pal = app.palette;
    let s = app.scale;
    match *b {
        Block::Title(k) => {
            let t = app.t(k);
            label(app, pm, t, bx.x, bx.y + 28.0, 22.0, pal.text, bx.w);
        }
        Block::Space(_) => {}
        Block::Body(k) => {
            let lines = body_lines(app, k);
            for (i, l) in lines.iter().enumerate() {
                label(
                    app,
                    pm,
                    l,
                    bx.x,
                    bx.y + 18.0 + i as f32 * 20.0,
                    14.0,
                    pal.dim,
                    bx.w,
                );
            }
        }
        Block::Button(action, k) => {
            let b2 = r(bx.x, bx.y + 6.0, bx.w, bx.h - 12.0);
            let danger = action == Action::Restore;
            fill_round(pm, b2, 10.0, if danger { pal.danger } else { pal.row }, s);
            if !danger {
                ring_edge(pm, b2, 10.0, pal.edge, s);
            }
            let c = if danger {
                (255, 255, 255, 255)
            } else {
                pal.text
            };
            let c = if danger && pal.accent == (255, 255, 0, 255) {
                pal.on_accent
            } else {
                c
            };
            let t = app.t(k);
            centred(
                app,
                pm,
                t,
                b2.x + b2.w / 2.0,
                b2.y + b2.h / 2.0,
                14.0,
                c,
                b2.w - 20.0,
            );
            if focused {
                ring(pm, b2, 12.0, pal.ring, s);
            }
            push(app, b2, action, 0, Some(bi));
        }
        Block::Field(i) => draw_field(app, pm, i, bi, bx, focused),
    }
}

fn draw_field(app: &mut App, pm: &mut Pixmap, i: usize, bi: usize, bx: Box2, focused: bool) {
    let pal = app.palette;
    let s = app.scale;
    let fld = model::field(i);
    let row = r(bx.x, bx.y + 4.0, bx.w, bx.h - 8.0);
    fill_round(pm, row, 10.0, pal.row, s);
    ring_edge(pm, row, 10.0, pal.edge, s);
    let name = app.t(fld.label);
    let note = if matches!(app.mode, Mode::Settings) {
        Some(app.t(if fld.live {
            "ui.live_note"
        } else {
            "ui.restart_note"
        }))
    } else {
        None
    };
    let label_w = row.w - 330.0;
    match note {
        Some(n) => {
            label(
                app,
                pm,
                name,
                row.x + 16.0,
                row.y + 17.0,
                14.0,
                pal.text,
                label_w,
            );
            label(
                app,
                pm,
                n,
                row.x + 16.0,
                row.y + 35.0,
                11.0,
                pal.dim,
                label_w,
            );
        }
        None => label(
            app,
            pm,
            name,
            row.x + 16.0,
            row.y + row.h / 2.0,
            14.0,
            pal.text,
            label_w,
        ),
    }
    let value = macoz_core::settings_model::get(&app.config, fld.path);
    let cy = row.y + row.h / 2.0;
    let right = row.x + row.w - 14.0;
    match fld.kind {
        Kind::Toggle => {
            let on = matches!(value, Setting::Bool(true));
            let t = r(right - 46.0, cy - 13.0, 46.0, 26.0);
            fill_round(pm, t, 13.0, if on { pal.accent } else { pal.track }, s);
            let knob_x = if on { t.x + t.w - 13.0 } else { t.x + 13.0 };
            fill_circle(
                pm,
                knob_x * s,
                cy * s,
                10.0 * s,
                if on {
                    pal.on_accent
                } else {
                    (255, 255, 255, 255)
                },
            );
            push(app, t, Action::Field(i), 0, Some(bi));
            // Clicking anywhere on the row toggles it.
            push(app, row, Action::Field(i), 0, Some(bi));
            if focused {
                ring(pm, row, 12.0, pal.ring, s);
            }
        }
        Kind::Choice(options) => {
            let cur = match &value {
                Setting::Text(t) => t.as_str(),
                _ => "",
            };
            let shown = options
                .iter()
                .find(|(v, _)| *v == cur)
                .map_or(cur, |(_, k)| app.t(k));
            let w = 250.0;
            let c = r(right - w, cy - 16.0, w, 32.0);
            fill_round(pm, c, 8.0, pal.row, s);
            ring_edge(pm, c, 8.0, pal.edge, s);
            line(
                pm,
                &[
                    ((c.x + 16.0) * s, (cy - 5.0) * s),
                    ((c.x + 11.0) * s, cy * s),
                    ((c.x + 16.0) * s, (cy + 5.0) * s),
                ],
                pal.dim,
                1.6 * s,
            );
            line(
                pm,
                &[
                    ((c.x + w - 16.0) * s, (cy - 5.0) * s),
                    ((c.x + w - 11.0) * s, cy * s),
                    ((c.x + w - 16.0) * s, (cy + 5.0) * s),
                ],
                pal.dim,
                1.6 * s,
            );
            centred(app, pm, shown, c.x + w / 2.0, cy, 13.0, pal.text, w - 56.0);
            push(app, r(c.x, c.y, 40.0, c.h), Action::Field(i), 1, Some(bi));
            push(
                app,
                r(c.x + 40.0, c.y, w - 40.0, c.h),
                Action::Field(i),
                2,
                Some(bi),
            );
            if focused {
                ring(pm, c, 10.0, pal.ring, s);
            }
        }
        Kind::Number { .. } => {
            let n = if let Setting::Int(n) = value { n } else { 0 };
            let w = 170.0;
            let c = r(right - w, cy - 16.0, w, 32.0);
            fill_round(pm, c, 8.0, pal.row, s);
            ring_edge(pm, c, 8.0, pal.edge, s);
            line(
                pm,
                &[((c.x + 12.0) * s, cy * s), ((c.x + 22.0) * s, cy * s)],
                pal.text,
                1.8 * s,
            );
            line(
                pm,
                &[
                    ((c.x + w - 22.0) * s, cy * s),
                    ((c.x + w - 12.0) * s, cy * s),
                ],
                pal.text,
                1.8 * s,
            );
            line(
                pm,
                &[
                    ((c.x + w - 17.0) * s, (cy - 5.0) * s),
                    ((c.x + w - 17.0) * s, (cy + 5.0) * s),
                ],
                pal.text,
                1.8 * s,
            );
            centred(
                app,
                pm,
                &n.to_string(),
                c.x + w / 2.0,
                cy,
                13.0,
                pal.text,
                w - 60.0,
            );
            push(app, r(c.x, c.y, 44.0, c.h), Action::Field(i), 1, Some(bi));
            push(
                app,
                r(c.x + w - 44.0, c.y, 44.0, c.h),
                Action::Field(i),
                2,
                Some(bi),
            );
            if focused {
                ring(pm, c, 10.0, pal.ring, s);
            }
        }
        Kind::Text | Kind::OptionalDecimal => {
            let w = 300.0;
            let c = r(right - w, cy - 16.0, w, 32.0);
            let editing = app
                .editing
                .as_ref()
                .filter(|e| e.field == i)
                .map(|e| e.text.clone());
            fill_round(pm, c, 8.0, pal.row, s);
            if editing.is_some() {
                ring(pm, c, 10.0, pal.accent, s);
            } else {
                ring_edge(pm, c, 8.0, pal.edge, s);
            }
            let shown = match (&editing, &value) {
                (Some(t), _) => format!("{t}|"),
                (None, Setting::Text(t)) => t.clone(),
                _ => String::new(),
            };
            label(app, pm, &shown, c.x + 12.0, cy, 13.0, pal.text, w - 24.0);
            push(app, c, Action::Field(i), 0, Some(bi));
            if focused && editing.is_none() {
                ring(pm, c, 10.0, pal.ring, s);
            }
        }
    }
}
