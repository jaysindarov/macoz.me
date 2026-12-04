//! Other apps' notification-area icons, mirrored into the menu bar (`knowledge.md` #34).
//!
//! Windows 11 keeps what it needs in `HKCU\Control Panel\NotifyIconSettings`: one key per icon
//! an app ever registered, with its executable, tooltip and a PNG snapshot of the icon. That
//! list is stale (an app that has quit, or an old build, leaves its key behind), so an icon
//! counts only while a program of that file name is running. Windows' own icons and Macoz's are left out.
//! Clicks are proxied through UI Automation (`macoz-winapi`), matched by name.

/// One registry key under `NotifyIconSettings`, as read.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayRecord {
    pub key: String,
    pub executable: String,
    pub tooltip: String,
    /// PNG bytes of the icon, when the key has them.
    pub icon_png: Vec<u8>,
}

/// An icon to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TrayIcon {
    pub key: String,
    pub executable: String,
    /// What to call it: the tooltip, else the program's file name.
    pub name: String,
    pub icon_png: Vec<u8>,
}

fn normalize(path: &str) -> String {
    path.trim().replace('/', "\\").to_ascii_lowercase()
}

/// Paths that are Windows' own: written by Windows as `{KnownFolderGuid}\file.exe`, or under
/// the Windows folder.
fn is_windows_owned(path: &str, windir: &str) -> bool {
    let p = normalize(path);
    p.starts_with('{') || (!windir.is_empty() && p.starts_with(&normalize(windir)))
}

/// File name without directory or `.exe`.
pub fn program_name(path: &str) -> String {
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    file.strip_suffix(".exe")
        .or_else(|| file.strip_suffix(".EXE"))
        .unwrap_or(file)
        .to_string()
}

/// The icons to mirror: running programs' icons, minus Windows' and Macoz's own, one per
/// program, sorted by name. `running` holds the file names of running programs (`onedrive.exe`),
/// which the process snapshot gives for free: asking for each one's full path costs a handle per
/// process, several times the whole bar's idle budget.
pub fn visible_icons(
    records: &[TrayRecord],
    running: &[String],
    windir: &str,
    own_exe_names: &[&str],
) -> Vec<TrayIcon> {
    let running: Vec<String> = running.iter().map(|p| file_name(p)).collect();
    let mut icons: Vec<TrayIcon> = Vec::new();
    for r in records {
        let exe = normalize(&r.executable);
        if r.executable.is_empty()
            || is_windows_owned(&r.executable, windir)
            || !running.contains(&file_name(&r.executable))
        {
            continue;
        }
        let stem = program_name(&r.executable);
        if own_exe_names.iter().any(|n| n.eq_ignore_ascii_case(&stem)) {
            continue;
        }
        // An app can register several icons; the bar has room for its first.
        if icons.iter().any(|i| normalize(&i.executable) == exe) {
            continue;
        }
        let name = if r.tooltip.trim().is_empty() {
            stem
        } else {
            first_line(&r.tooltip)
        };
        icons.push(TrayIcon {
            key: r.key.clone(),
            executable: r.executable.clone(),
            name,
            icon_png: r.icon_png.clone(),
        });
    }
    icons.sort_by_key(|a| a.name.to_lowercase());
    icons
}

/// Lower-case file name: `C:\A\OneDrive.exe` and `onedrive.exe` are the same program.
fn file_name(path: &str) -> String {
    normalize(path.rsplit(['\\', '/']).next().unwrap_or(path))
}

fn first_line(s: &str) -> String {
    s.lines().next().unwrap_or("").trim().to_string()
}

/// `icons` without the programs the user chose to hide (file names, any case).
pub fn without_hidden(icons: Vec<TrayIcon>, hidden: &[String]) -> Vec<TrayIcon> {
    icons
        .into_iter()
        .filter(|i| {
            !hidden
                .iter()
                .any(|h| file_name(h) == file_name(&i.executable))
        })
        .collect()
}

/// Does the tray button Windows names `ui_name` (its tooltip, possibly several lines such as
/// `OneDrive\nNot signed in`) belong to this icon? By the program's name appearing in it, or
/// by the registered tooltip's first line.
pub fn ui_name_matches(icon: &TrayIcon, ui_name: &str) -> bool {
    let ui = ui_name.to_lowercase();
    let stem = program_name(&icon.executable).to_lowercase();
    let first = icon.name.to_lowercase();
    (!stem.is_empty() && ui.contains(&stem)) || (!first.is_empty() && ui.contains(&first))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rec(exe: &str, tip: &str) -> TrayRecord {
        TrayRecord {
            key: exe.into(),
            executable: exe.into(),
            tooltip: tip.into(),
            icon_png: vec![1, 2, 3],
        }
    }

    /// The VM's real `NotifyIconSettings` keys (names shortened).
    fn vm_records() -> Vec<TrayRecord> {
        vec![
            rec(
                r"C:\Users\macoz\macoz\target\release\macoz-shell.exe",
                "Macoz 0.1.0",
            ),
            rec(
                r"C:\Users\macoz\macoz\target\debug\macoz-shell.exe",
                "Macoz 0.1.0",
            ),
            rec(
                r"{1AC14E77-02E7-4E5D-B744-2EB1AE5198B7}\SecurityHealthSystray.exe",
                "",
            ),
            rec(
                r"C:\Users\macoz\AppData\Local\Microsoft\OneDrive\OneDrive.exe",
                "",
            ),
            rec(r"{F38BF404-1D43-42F2-9305-67DE0B28FC23}\explorer.exe", ""),
        ]
    }

    fn running() -> Vec<String> {
        vec![
            "OneDrive.exe".into(),
            "macoz-shell.exe".into(),
            "SecurityHealthSystray.exe".into(),
        ]
    }

    #[test]
    fn only_running_third_party_icons_remain() {
        let icons = visible_icons(
            &vm_records(),
            &running(),
            r"C:\Windows",
            &["macoz-shell", "macoz-dock"],
        );
        assert_eq!(icons.len(), 1);
        assert_eq!(icons[0].name, "OneDrive");
        assert_eq!(icons[0].icon_png, [1, 2, 3]);
    }

    #[test]
    fn macoz_and_windows_icons_are_left_out_and_stale_keys_ignored() {
        let none = visible_icons(&vm_records(), &[], r"C:\Windows", &[]);
        assert!(none.is_empty(), "nothing running");
        let with_own = visible_icons(&vm_records(), &running(), r"C:\Windows", &[]);
        assert!(
            with_own.iter().any(|i| i.name == "Macoz 0.1.0"),
            "own exclusion is by name list"
        );
        let paths_under_windows = [rec(r"C:\Windows\System32\foo.exe", "Foo")];
        assert!(visible_icons(
            &paths_under_windows,
            &[r"C:\Windows\System32\foo.exe".into()],
            r"C:\Windows",
            &[]
        )
        .is_empty());
    }

    #[test]
    fn matching_is_case_insensitive_and_one_icon_per_program() {
        let two = [
            rec(r"C:\A\Tool.exe", "Tool"),
            rec(r"c:\a\tool.exe", "Tool again"),
        ];
        let icons = visible_icons(&two, &[r"C:\a\TOOL.EXE".into()], "", &[]);
        assert_eq!(icons.len(), 1);
    }

    #[test]
    fn multi_line_tooltips_use_their_first_line_and_sorting_is_by_name() {
        let r = [
            rec(r"C:\x\zed.exe", "Zed\nsecond line"),
            rec(r"C:\x\alpha.exe", ""),
        ];
        let icons = visible_icons(
            &r,
            &[r"C:\x\zed.exe".into(), r"C:\x\alpha.exe".into()],
            "",
            &[],
        );
        assert_eq!(
            icons.iter().map(|i| i.name.as_str()).collect::<Vec<_>>(),
            ["alpha", "Zed"]
        );
    }

    #[test]
    fn hidden_programs_are_dropped_by_file_name() {
        let icons = visible_icons(&vm_records(), &running(), r"C:\Windows", &["macoz-shell"]);
        assert_eq!(
            without_hidden(icons.clone(), &["onedrive.EXE".into()]).len(),
            0
        );
        assert_eq!(without_hidden(icons, &["other.exe".into()]).len(), 1);
    }

    #[test]
    fn windows_button_names_are_matched_to_icons() {
        let one =
            visible_icons(&vm_records(), &running(), r"C:\Windows", &["macoz-shell"]).remove(0);
        assert!(ui_name_matches(&one, "OneDrive\nNot signed in"));
        assert!(ui_name_matches(&one, "onedrive - Personal"));
        assert!(!ui_name_matches(
            &one,
            "Windows Security - Actions recommended."
        ));
    }

    #[test]
    fn the_real_icon_snapshot_is_a_png_the_renderer_can_use() {
        let bytes = include_bytes!("testdata/tray_onedrive.png");
        assert_eq!(&bytes[..8], b"\x89PNG\r\n\x1a\n");
    }
}
