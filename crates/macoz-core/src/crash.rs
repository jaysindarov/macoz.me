//! Crash reports that keep nothing private (`plan.md` Phase 7).
//!
//! A panic writes a short text report into `%APPDATA%\Macoz\crashes`. Before anything is written
//! it goes through [`scrub`], which removes what could identify the person or what they were
//! doing: file paths (except Macoz's own source paths), programs' names, window titles, the
//! Windows user name and the computer name. Nothing is ever sent anywhere by Macoz; the reports
//! sit on disk for the person to read and attach to a bug report if they choose.

/// Names that must never appear in a report: the user name, computer name and similar.
#[derive(Clone, Debug, Default)]
pub struct Private {
    pub words: Vec<String>,
}

impl Private {
    pub fn from_env() -> Self {
        let mut words = Vec::new();
        for var in ["USERNAME", "COMPUTERNAME", "USERDOMAIN", "USER", "HOSTNAME"] {
            if let Ok(v) = std::env::var(var) {
                // "macoz" would mangle Macoz's own crate and program names in the report.
                if v.len() >= 3 && !v.eq_ignore_ascii_case("macoz") {
                    words.push(v);
                }
            }
        }
        Self { words }
    }
}

fn path_start(chars: &[char], i: usize) -> bool {
    let c = chars[i];
    let next = chars.get(i + 1).copied();
    let after = chars.get(i + 2).copied();
    // `C:\` or `C:/`; a drive letter must not be the tail of a longer word.
    let drive = c.is_ascii_alphabetic()
        && next == Some(':')
        && matches!(after, Some('\\') | Some('/'))
        && (i == 0 || !chars[i - 1].is_alphanumeric());
    let unc = c == '\\' && next == Some('\\') && after.is_some_and(|a| a.is_alphanumeric());
    drive || unc
}

fn path_end(c: char) -> bool {
    c.is_whitespace()
        || matches!(
            c,
            '"' | '\'' | '<' | '>' | '|' | '*' | '?' | ')' | ',' | ';'
        )
}

/// A file name with spaces ("secret plan.docx") ends the path token early; if the last segment
/// so far has no extension, absorb up to four following words until one that does.
fn absorb_spaced_file_name(chars: &[char], start: usize, end: usize) -> usize {
    let last_segment_has_dot = chars[start..end]
        .iter()
        .rev()
        .take_while(|c| !matches!(**c, '\\' | '/'))
        .any(|c| *c == '.');
    if last_segment_has_dot {
        return end;
    }
    let mut j = end;
    for _ in 0..4 {
        if chars.get(j) != Some(&' ') {
            return end;
        }
        let word_start = j + 1;
        let mut k = word_start;
        while k < chars.len() && !path_end(chars[k]) && !matches!(chars[k], '\\' | '/') {
            k += 1;
        }
        if k == word_start {
            return end;
        }
        let word: String = chars[word_start..k].iter().collect();
        if let Some((_, ext)) = word.rsplit_once('.') {
            if (1..=5).contains(&ext.len()) && ext.chars().all(|c| c.is_ascii_alphanumeric()) {
                return k;
            }
        }
        j = k;
    }
    end
}

/// Keep a path only when it is Macoz's own source or Rust's standard library, and then only the
/// part from `crates/` or `library/` on.
fn keep_part(path: &str) -> Option<&str> {
    let norm = |p: &str| p.replace('\\', "/");
    let n = norm(path);
    for marker in ["crates/macoz-", "library/"] {
        if let Some(at) = n.find(marker) {
            // Same byte offset in the original: `\` and `/` are both one byte.
            return Some(&path[at..]);
        }
    }
    None
}

/// `text` with paths, program names, window titles and private words removed.
pub fn scrub(text: &str, private: &Private) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < chars.len() {
        if path_start(&chars, i) {
            let mut j = i;
            while j < chars.len() && !path_end(chars[j]) {
                j += 1;
            }
            j = absorb_spaced_file_name(&chars, i, j);
            let path: String = chars[i..j].iter().collect();
            match keep_part(&path) {
                Some(rest) => out.push_str(rest),
                None => out.push_str("<path>"),
            }
            i = j;
        } else {
            out.push(chars[i]);
            i += 1;
        }
    }
    let mut out = hide_titles(&out);
    out = hide_programs(&out);
    for w in &private.words {
        out = replace_ci(&out, w, "<private>");
    }
    out
}

/// `title: "anything"` and `title="anything"` become `title: "<hidden>"`.
fn hide_titles(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut rest = text;
    while let Some(at) = find_title(rest) {
        let (head, tail) = rest.split_at(at.0);
        out.push_str(head);
        out.push_str(&tail[..at.1]);
        out.push_str("\"<hidden>\"");
        // Skip the quoted value, honouring `\"`.
        let value = &tail[at.1..];
        let mut end = 1;
        let b = value.as_bytes();
        while end < b.len() {
            if b[end] == b'\\' {
                end += 2;
                continue;
            }
            if b[end] == b'"' {
                end += 1;
                break;
            }
            end += 1;
        }
        rest = &value[end.min(value.len())..];
    }
    out.push_str(rest);
    out
}

/// Where a `title` label followed by a quote starts: (offset, length up to the opening quote).
fn find_title(text: &str) -> Option<(usize, usize)> {
    let lower = text.to_ascii_lowercase();
    let mut from = 0;
    while let Some(p) = lower[from..].find("title") {
        let start = from + p;
        let mut j = start + 5;
        let bytes = text.as_bytes();
        while j < bytes.len() && matches!(bytes[j], b' ' | b':' | b'=') {
            j += 1;
        }
        if j > start + 5 && j < bytes.len() && bytes[j] == b'"' {
            return Some((start, j - start));
        }
        from = start + 5;
    }
    None
}

/// `name.exe` becomes `<program>` unless it is one of Macoz's own.
fn hide_programs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for (n, word) in text
        .split_inclusive(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')' | ',' | ':')
        })
        .enumerate()
    {
        let _ = n;
        let trimmed = word.trim_end_matches(|c: char| {
            c.is_whitespace() || matches!(c, '"' | '\'' | '(' | ')' | ',' | ':')
        });
        let lower = trimmed.to_ascii_lowercase();
        if lower.ends_with(".exe") && !lower.starts_with("macoz-") && !lower.starts_with("macoz.") {
            out.push_str("<program>");
            out.push_str(&word[trimmed.len()..]);
        } else {
            out.push_str(word);
        }
    }
    out
}

fn replace_ci(text: &str, needle: &str, with: &str) -> String {
    if needle.is_empty() {
        return text.to_string();
    }
    let (lt, ln) = (text.to_ascii_lowercase(), needle.to_ascii_lowercase());
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(p) = lt[i..].find(&ln) {
        out.push_str(&text[i..i + p]);
        out.push_str(with);
        i += p + needle.len();
    }
    out.push_str(&text[i..]);
    out
}

/// The text of a report.
pub fn report(
    component: &str,
    version: &str,
    arch: &str,
    message: &str,
    location: &str,
    backtrace: &str,
    private: &Private,
) -> String {
    let body = format!(
        "component: {component}\nversion: {version}\narch: {arch}\n\nmessage: {message}\nlocation: {location}\n\nbacktrace:\n{backtrace}\n"
    );
    format!(
        "Macoz crash report (private details removed: paths, program names, window titles, user and PC name)\n\n{}",
        scrub(&body, private)
    )
}

/// Folder of saved reports.
pub fn dir() -> Option<std::path::PathBuf> {
    let d = crate::paths::data_dir().ok()?.join("crashes");
    std::fs::create_dir_all(&d).ok()?;
    Some(d)
}

/// Make panics in this process leave a scrubbed report in [`dir`], then carry on with whatever
/// handler was there before (so the log line and the taskbar restore still happen).
pub fn install(component: &'static str) {
    let previous = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        if let Some(d) = dir() {
            let message = info
                .payload()
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| info.payload().downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "(no message)".into());
            let location = info
                .location()
                .map(|l| format!("{}:{}", l.file(), l.line()))
                .unwrap_or_default();
            let backtrace = std::backtrace::Backtrace::force_capture().to_string();
            let text = report(
                component,
                crate::VERSION,
                std::env::consts::ARCH,
                &message,
                &location,
                &backtrace,
                &Private::from_env(),
            );
            let stamp = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .map_or(0, |d| d.as_secs());
            let _ = std::fs::write(d.join(format!("{component}-{stamp}.txt")), text);
            prune(&d, 20);
        }
        previous(info);
    }));
}

/// Keep only the newest `keep` reports.
fn prune(dir: &std::path::Path, keep: usize) {
    let Ok(read) = std::fs::read_dir(dir) else {
        return;
    };
    let mut files: Vec<_> = read
        .filter_map(Result::ok)
        .filter_map(|e| Some((e.metadata().ok()?.modified().ok()?, e.path())))
        .collect();
    files.sort();
    let excess = files.len().saturating_sub(keep);
    for (_, p) in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(p);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p() -> Private {
        Private {
            words: vec!["jaysindar".into(), "DESK-4F2".into()],
        }
    }

    #[test]
    fn paths_are_replaced_but_macoz_source_is_kept() {
        let t = scrub(
            r"opened C:\Users\jaysindar\Documents\secret plan.docx failed",
            &p(),
        );
        assert!(!t.contains("jaysindar") && !t.contains("Documents"), "{t}");
        assert!(t.contains("<path>"));
        let t = scrub(
            r"at C:\Users\x\something\crates\macoz-dock\src\main.rs:123:9",
            &p(),
        );
        assert_eq!(t, r"at crates\macoz-dock\src\main.rs:123:9");
        let t = scrub("at /rustc/abc123/library/core/src/option.rs:1:1", &p());
        assert!(t.contains("library/core/src/option.rs:1:1"), "{t}");
        assert!(scrub(r"\\server\share\file.txt", &p()).contains("<path>"));
    }

    #[test]
    fn file_names_with_spaces_do_not_leak_their_tail() {
        let t = scrub(r"opening C:\Users\x\Documents\secret plan.docx now", &p());
        assert_eq!(t, "opening <path> now");
        let t = scrub(r"failed C:\Users\x\Documents\notes", &p());
        assert_eq!(t, "failed <path>");
        // Not absorbed when no extension follows soon.
        let t = scrub(r"in C:\a\b and then something else entirely", &p());
        assert_eq!(t, "in <path> and then something else entirely");
    }

    #[test]
    fn window_titles_are_hidden() {
        let t = scrub(
            r#"WindowInfo { id: WindowId(5), title: "Bank statement - Chrome", pid: 4 }"#,
            &p(),
        );
        assert!(!t.contains("Bank") && !t.contains("Chrome"), "{t}");
        assert!(t.contains(r#"title: "<hidden>""#));
        assert!(t.contains("pid: 4"), "the rest survives: {t}");
        let t = scrub(r#"title="a \"quoted\" name" next"#, &p());
        assert!(!t.contains("quoted") && t.ends_with(" next"), "{t}");
    }

    #[test]
    fn program_names_are_hidden_except_ours() {
        let t = scrub(
            "window of chrome.exe and macoz-dock.exe and Spotify.EXE",
            &p(),
        );
        assert!(
            !t.to_lowercase().contains("chrome") && !t.to_lowercase().contains("spotify"),
            "{t}"
        );
        assert!(t.contains("macoz-dock.exe"));
    }

    #[test]
    fn user_and_pc_names_go_anywhere_they_appear() {
        let t = scrub("hello JAYSINDAR from desk-4f2!", &p());
        assert_eq!(t, "hello <private> from <private>!");
    }

    #[test]
    fn a_drive_letter_inside_a_word_is_not_a_path() {
        assert_eq!(
            scrub("ratio a:b and x:/y", &Private::default()),
            "ratio a:b and <path>"
        );
        assert_eq!(scrub("see:\\n", &Private::default()), "see:\\n");
    }

    #[test]
    fn a_report_has_the_pieces() {
        let r = report(
            "dock",
            "0.1.0",
            "aarch64",
            "index out of bounds",
            r"C:\Users\jaysindar\x\crates\macoz-dock\src\main.rs:9",
            "frame 0",
            &p(),
        );
        assert!(r.contains("component: dock") && r.contains("crates\\macoz-dock\\src\\main.rs:9"));
        assert!(!r.contains("jaysindar"));
    }
}
