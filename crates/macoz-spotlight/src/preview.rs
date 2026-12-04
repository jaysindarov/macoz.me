//! Building the preview pane's content on a worker thread: thumbnails from the shell, text
//! excerpts, media tags, folder counts.

use std::path::Path;
use std::sync::mpsc::{Receiver, Sender};
use std::time::Duration;

use macoz_core::preview::{clock, format_date, human_size, kind_of, text_excerpt, PreviewKind};
use macoz_winapi::apps::ComApartment;
use macoz_winapi::{icons, media};
use tiny_skia::Pixmap;
use tracing::{info, warn};

use crate::view::Preview;

/// Ask for the preview of `path`; the thumbnail is fetched `px` pixels square.
pub struct Job {
    pub path: String,
    pub is_folder: bool,
    pub px: u32,
}

/// How long to wait after the highlight moves before doing any work (arrow-key repeat).
const DEBOUNCE: Duration = Duration::from_millis(110);
const TEXT_LINES: usize = 22;
const TEXT_CHARS: usize = 54;
/// Never read more than this to show a text excerpt.
const TEXT_BYTES: usize = 8 * 1024;

pub fn spawn(rx: Receiver<Job>, tx: Sender<crate::Msg>, wake: impl Fn() + Send + 'static) {
    let spawned = std::thread::Builder::new()
        .name("macoz-preview".into())
        .spawn(move || {
            let Ok(_com) = ComApartment::enter() else {
                return;
            };
            while let Ok(mut job) = rx.recv() {
                while let Ok(newer) = rx.recv_timeout(DEBOUNCE) {
                    job = newer;
                }
                let started = std::time::Instant::now();
                let preview = build(&job);
                info!(ms = started.elapsed().as_millis() as u64, "preview built");
                let _ = tx.send(crate::Msg::Preview(preview));
                wake();
            }
        });
    if let Err(err) = spawned {
        warn!(error = %err, "could not start the preview thread");
    }
}

fn pixmap(icon: icons::IconBitmap) -> Option<Pixmap> {
    let mut pm = Pixmap::new(icon.width, icon.height)?;
    for (dst, src) in pm
        .data_mut()
        .chunks_exact_mut(4)
        .zip(icon.rgba.chunks_exact(4))
    {
        let a = u32::from(src[3]);
        dst[0] = (u32::from(src[0]) * a / 255) as u8;
        dst[1] = (u32::from(src[1]) * a / 255) as u8;
        dst[2] = (u32::from(src[2]) * a / 255) as u8;
        dst[3] = src[3];
    }
    Some(pm)
}

/// PNG bytes to a premultiplied pixmap.
fn decode_png(bytes: &[u8]) -> Option<Pixmap> {
    let mut decoder = png::Decoder::new(bytes);
    decoder.set_transformations(png::Transformations::normalize_to_color8());
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    buf.truncate(info.buffer_size());
    let rgba: Vec<u8> = match info.color_type {
        png::ColorType::Rgba => buf,
        png::ColorType::Rgb => buf
            .chunks_exact(3)
            .flat_map(|p| [p[0], p[1], p[2], 255])
            .collect(),
        png::ColorType::GrayscaleAlpha => buf
            .chunks_exact(2)
            .flat_map(|p| [p[0], p[0], p[0], p[1]])
            .collect(),
        png::ColorType::Grayscale => buf.iter().flat_map(|&g| [g, g, g, 255]).collect(),
        png::ColorType::Indexed => return None,
    };
    pixmap(icons::IconBitmap {
        width: info.width,
        height: info.height,
        rgba,
    })
}

fn build(job: &Job) -> Preview {
    let path = Path::new(&job.path);
    let kind = kind_of(&job.path, job.is_folder);
    let title = path
        .file_name()
        .map_or_else(|| job.path.clone(), |n| n.to_string_lossy().into_owned());
    let mut facts = Vec::new();
    let mut text = Vec::new();
    let meta = std::fs::metadata(path).ok();

    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_uppercase())
        .unwrap_or_default();
    match kind {
        PreviewKind::Folder => facts.push("Folder".to_string()),
        _ if ext.is_empty() => facts.push("File".to_string()),
        _ => facts.push(format!("{ext} file")),
    }
    if let Some(m) = &meta {
        if !m.is_dir() {
            facts.push(human_size(m.len()));
        }
        if let Ok(t) = m.modified() {
            if let Ok(d) = t.duration_since(std::time::UNIX_EPOCH) {
                facts.push(format!("Modified {}", format_date(d.as_secs() as i64)));
            }
        }
    }
    if kind == PreviewKind::Folder {
        if let Ok(rd) = std::fs::read_dir(path) {
            let n = rd.take(1000).count();
            facts.push(if n >= 1000 {
                "1000+ items".to_string()
            } else {
                format!("{n} item{}", if n == 1 { "" } else { "s" })
            });
        }
    }
    let mut want_image = !matches!(kind, PreviewKind::Text);
    if kind == PreviewKind::Text {
        use std::io::Read;
        if let Ok(mut f) = std::fs::File::open(path) {
            let mut buf = vec![0u8; TEXT_BYTES];
            let n = f.read(&mut buf).unwrap_or(0);
            buf.truncate(n);
            match text_excerpt(&buf, TEXT_LINES, TEXT_CHARS) {
                Some(lines) => text = lines,
                // Not text after all (binary with a text-looking name): show its icon instead.
                None => want_image = true,
            }
        }
    }
    if kind == PreviewKind::Audio {
        if let Some(tags) = media::tags(&job.path) {
            if let Some(t) = tags.title.filter(|t| *t != title) {
                facts.insert(0, t);
            }
            if let Some(a) = tags.artist {
                facts.push(a);
            }
            if let Some(a) = tags.album {
                facts.push(a);
            }
            if let Some(s) = tags.seconds {
                facts.push(clock(s));
            }
        }
    }
    let pdf_page = (ext == "PDF")
        .then(|| macoz_winapi::pdf::first_page_png(&job.path, job.px).ok())
        .flatten()
        .and_then(|bytes| decode_png(&bytes));
    let image = if let Some(page) = pdf_page {
        Some(page)
    } else if want_image {
        // Plain files only have an icon; give it a smaller size so it does not look blurry.
        let px = if kind == PreviewKind::Thumbnail {
            job.px
        } else {
            job.px.min(96)
        };
        icons::for_path(&job.path, px).ok().and_then(pixmap)
    } else {
        None
    };
    Preview {
        path: job.path.clone(),
        title,
        facts,
        text,
        image,
    }
}
