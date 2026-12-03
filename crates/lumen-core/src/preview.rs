//! What the Spotlight preview pane shows for a file — `plan.md` Phase 4 ("Quick-Look-ish").
//!
//! This module only decides *what* to show and formats it. Reading the file, asking the shell
//! for a thumbnail and reading media tags happen in the Spotlight process.

/// How a path should be previewed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PreviewKind {
    /// Pictures, PDFs, video, Office documents: the shell can draw a thumbnail.
    Thumbnail,
    /// Plain text and source code: the first lines.
    Text,
    /// Music: title, artist, album, length (tags), plus the cover art when the shell has it.
    Audio,
    /// A folder: how many items it holds.
    Folder,
    /// Anything else: name, size, date.
    Plain,
}

const THUMBNAIL: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "bmp", "webp", "tif", "tiff", "heic", "avif", "ico", "pdf", "mp4",
    "mov", "mkv", "avi", "wmv", "webm", "m4v", "docx", "xlsx", "pptx", "doc", "xls", "ppt", "svg",
];
const TEXT: &[&str] = &[
    "txt",
    "md",
    "markdown",
    "log",
    "json",
    "toml",
    "yaml",
    "yml",
    "ini",
    "cfg",
    "conf",
    "csv",
    "tsv",
    "xml",
    "html",
    "htm",
    "css",
    "js",
    "mjs",
    "ts",
    "tsx",
    "jsx",
    "py",
    "rs",
    "c",
    "h",
    "cpp",
    "hpp",
    "cs",
    "java",
    "kt",
    "go",
    "rb",
    "php",
    "sh",
    "bat",
    "cmd",
    "ps1",
    "sql",
    "lua",
    "swift",
    "tex",
    "rtf",
    "env",
    "gitignore",
    "lock",
];
const AUDIO: &[&str] = &[
    "mp3", "wav", "flac", "m4a", "aac", "wma", "ogg", "opus", "aiff",
];

/// Pick the preview for `path`.
pub fn kind_of(path: &str, is_folder: bool) -> PreviewKind {
    if is_folder {
        return PreviewKind::Folder;
    }
    let name = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let ext = name
        .rsplit_once('.')
        .map(|(_, e)| e.to_ascii_lowercase())
        .unwrap_or_default();
    let ext = ext.as_str();
    if THUMBNAIL.contains(&ext) {
        PreviewKind::Thumbnail
    } else if AUDIO.contains(&ext) {
        PreviewKind::Audio
    } else if TEXT.contains(&ext) {
        PreviewKind::Text
    } else {
        PreviewKind::Plain
    }
}

/// "1.4 MB", "812 B".
pub fn human_size(bytes: u64) -> String {
    const UNITS: [&str; 5] = ["B", "KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    let mut v = bytes as f64;
    let mut u = 0;
    while v >= 1024.0 && u + 1 < UNITS.len() {
        v /= 1024.0;
        u += 1;
    }
    if v >= 100.0 {
        format!("{v:.0} {}", UNITS[u])
    } else {
        format!("{v:.1} {}", UNITS[u])
    }
}

/// "3:07", "1:02:03".
pub fn clock(seconds: u64) -> String {
    let (h, m, s) = (seconds / 3600, seconds / 60 % 60, seconds % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// "3 Dec 2026" for a Unix time (UTC; the pane is a hint, not a calendar).
pub fn format_date(unix: i64) -> String {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    // Days since 1970-01-01 to a civil date (Howard Hinnant's algorithm).
    let z = unix.div_euclid(86_400) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!("{day} {} {year}", MONTHS[(month - 1) as usize])
}

/// The first `max_lines` lines of `bytes` as text, or `None` if it does not look like text
/// (a NUL byte, or invalid UTF-8 other than a cut multi-byte tail). Lines are cut at
/// `max_chars` characters; tabs become spaces.
pub fn text_excerpt(bytes: &[u8], max_lines: usize, max_chars: usize) -> Option<Vec<String>> {
    // A UTF-16 file with a byte-order mark is common for Windows logs.
    let owned;
    let text: &str = if bytes.starts_with(&[0xFF, 0xFE]) {
        let units: Vec<u16> = bytes[2..]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        owned = String::from_utf16_lossy(&units);
        &owned
    } else {
        if bytes.contains(&0) {
            return None;
        }
        let bytes = bytes.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(bytes);
        match std::str::from_utf8(bytes) {
            Ok(t) => t,
            // The read may have cut a character in half.
            Err(e) if e.valid_up_to() + 4 > bytes.len() => {
                std::str::from_utf8(&bytes[..e.valid_up_to()]).ok()?
            }
            Err(_) => return None,
        }
    };
    let lines = text
        .lines()
        .take(max_lines)
        .map(|l| {
            let l = l.replace('\t', "    ");
            if l.chars().count() > max_chars {
                let cut: String = l.chars().take(max_chars).collect();
                format!("{cut}\u{2026}")
            } else {
                l
            }
        })
        .collect();
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds() {
        assert_eq!(kind_of("C:\\a\\Photo.JPG", false), PreviewKind::Thumbnail);
        assert_eq!(kind_of("C:\\a\\main.rs", false), PreviewKind::Text);
        assert_eq!(kind_of("C:\\a\\song.flac", false), PreviewKind::Audio);
        assert_eq!(kind_of("C:\\a\\blob.bin", false), PreviewKind::Plain);
        assert_eq!(kind_of("C:\\a", true), PreviewKind::Folder);
        assert_eq!(kind_of("C:\\a\\noext", false), PreviewKind::Plain);
    }

    #[test]
    fn sizes_and_clocks() {
        assert_eq!(human_size(812), "812 B");
        assert_eq!(human_size(1_468_006), "1.4 MB");
        assert_eq!(human_size(250 * 1024 * 1024), "250 MB");
        assert_eq!(clock(187), "3:07");
        assert_eq!(clock(3723), "1:02:03");
    }

    #[test]
    fn dates() {
        assert_eq!(format_date(0), "1 Jan 1970");
        assert_eq!(format_date(1_780_000_000), "28 May 2026");
        assert_eq!(format_date(951_782_400), "29 Feb 2000");
    }

    #[test]
    fn excerpts() {
        let t = text_excerpt(b"one\ntwo\tx\nthree\nfour", 3, 80).unwrap();
        assert_eq!(t, vec!["one", "two    x", "three"]);
        assert!(text_excerpt(b"ab\0cd", 3, 80).is_none());
        let long = "x".repeat(100);
        let t = text_excerpt(long.as_bytes(), 1, 10).unwrap();
        assert_eq!(t[0].chars().count(), 11);
        // A character cut in half at the end is tolerated.
        let cut = &"héllo".as_bytes()[..2];
        assert!(text_excerpt(cut, 1, 10).is_some());
        // UTF-16 with a BOM.
        let mut u16b = vec![0xFF, 0xFE];
        for u in "hi\nyo".encode_utf16() {
            u16b.extend_from_slice(&u.to_le_bytes());
        }
        assert_eq!(text_excerpt(&u16b, 5, 80).unwrap(), vec!["hi", "yo"]);
    }
}
