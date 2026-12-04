//! Getting apps into the dock: importing the Windows taskbar's pins, and turning a dropped
//! file into a pin.
//!
//! The taskbar keeps its pins in `HKCU\...\Explorer\Taskband\Favorites`, a binary blob of
//! shell item lists in no documented layout. Rather than parse the lists, this finds the
//! text inside it, in order: Store and system apps carry their AppUserModelID, classic apps
//! carry the name of their `.lnk` in `User Pinned\TaskBar`. Only strings that match an
//! installed app count, so stray text in the blob cannot pin anything. Tested against a real
//! blob read from the VM (`testdata/taskband_favorites.bin`, `knowledge.md` #22).

use crate::dock::{normalize_path, AppRecord};

/// Pins that are not in the Start menu are stored as `path:<full path to the .exe>`.
pub const PATH_PIN_PREFIX: &str = "path:";

/// The `.exe` behind a path pin.
pub fn path_pin_target(pin: &str) -> Option<&str> {
    pin.strip_prefix(PATH_PIN_PREFIX).filter(|p| !p.is_empty())
}

/// An app record for a path pin, so it shows, launches and matches windows like any other.
pub fn path_pin_record(pin: &str) -> Option<AppRecord> {
    let path = path_pin_target(pin)?;
    let file = path.rsplit(['\\', '/']).next().unwrap_or(path);
    let stem = file.rsplit_once('.').map_or(file, |(s, _)| s);
    Some(AppRecord {
        app_id: pin.to_string(),
        display_name: stem.to_string(),
        target_path: Some(path.to_string()),
    })
}

/// Runs of printable text stored as UTF-16LE, in file order. Both byte alignments are
/// scanned because items in the blob are packed without padding.
pub fn utf16_strings(blob: &[u8]) -> Vec<String> {
    const MIN_CHARS: usize = 6;
    let mut found: Vec<(usize, String)> = Vec::new();
    for align in 0..2 {
        let mut run: Vec<u16> = Vec::new();
        let mut start = align;
        let mut i = align;
        while i + 1 < blob.len() {
            let unit = u16::from_le_bytes([blob[i], blob[i + 1]]);
            if (0x20..0x7f).contains(&unit) {
                if run.is_empty() {
                    start = i;
                }
                run.push(unit);
            } else {
                if run.len() >= MIN_CHARS {
                    found.push((start, String::from_utf16_lossy(&run)));
                }
                run.clear();
            }
            i += 2;
        }
        if run.len() >= MIN_CHARS {
            found.push((start, String::from_utf16_lossy(&run)));
        }
    }
    found.sort_by_key(|(at, _)| *at);
    found.into_iter().map(|(_, s)| s).collect()
}

/// App IDs of the apps pinned to the taskbar, in taskbar order, from the `Favorites` blob.
pub fn pins_from_taskband(blob: &[u8], apps: &[AppRecord]) -> Vec<String> {
    let mut pins: Vec<String> = Vec::new();
    for text in utf16_strings(blob) {
        let found = apps
            .iter()
            .find(|a| a.app_id.eq_ignore_ascii_case(&text))
            .or_else(|| {
                let stem = text
                    .strip_suffix(".lnk")
                    .or_else(|| text.strip_suffix(".LNK"))?;
                apps.iter()
                    .find(|a| a.display_name.eq_ignore_ascii_case(stem))
            });
        if let Some(app) = found {
            if !pins.iter().any(|p| p.eq_ignore_ascii_case(&app.app_id)) {
                pins.push(app.app_id.clone());
            }
        }
    }
    pins
}

/// What a dropped `.exe` or shortcut target should pin.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DropPin {
    /// It is an installed app: pin it by its app ID.
    Installed(String),
    /// It is not: pin the executable itself.
    Path(String),
}

/// Choose the pin for a dropped program. `target` is the `.exe` (a shortcut's destination, or
/// the dropped file itself); a Start-menu entry that points at it wins over a bare path pin,
/// so the app keeps its proper name, icon and packaged identity.
pub fn pin_for_target(target: &str, apps: &[AppRecord]) -> DropPin {
    let wanted = normalize_path(target);
    match apps.iter().find(|a| {
        a.target_path
            .as_deref()
            .is_some_and(|t| normalize_path(t) == wanted)
    }) {
        Some(app) => DropPin::Installed(app.app_id.clone()),
        None => DropPin::Path(format!("{PATH_PIN_PREFIX}{target}")),
    }
}

/// `pinned` with `id` placed before `before` (or last), moving it if already present.
pub fn insert_pin(pinned: &[String], id: &str, before: Option<&str>) -> Vec<String> {
    if before.is_some_and(|b| b.eq_ignore_ascii_case(id)) {
        return pinned.to_vec(); // dropped onto its own place: nothing moves
    }
    let mut out: Vec<String> = pinned
        .iter()
        .filter(|p| !p.eq_ignore_ascii_case(id))
        .cloned()
        .collect();
    let at = before
        .and_then(|b| out.iter().position(|p| p.eq_ignore_ascii_case(b)))
        .unwrap_or(out.len());
    out.insert(at, id.to_string());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn app(id: &str, name: &str, target: Option<&str>) -> AppRecord {
        AppRecord {
            app_id: id.into(),
            display_name: name.into(),
            target_path: target.map(String::from),
        }
    }

    /// The VM's real `Favorites` value: File Explorer (a `.lnk`) and Outlook (an AUMID).
    const REAL_BLOB: &[u8] = include_bytes!("testdata/taskband_favorites.bin");

    fn vm_apps() -> Vec<AppRecord> {
        vec![
            app("Microsoft.Windows.Explorer", "File Explorer", None),
            app("MSEdge", "Microsoft Edge", None),
            app(
                "Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows",
                "Outlook",
                None,
            ),
            app(
                "Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
                "Notepad",
                None,
            ),
        ]
    }

    #[test]
    fn reads_the_real_taskbar_pins_in_order() {
        let pins = pins_from_taskband(REAL_BLOB, &vm_apps());
        assert_eq!(
            pins,
            [
                "Microsoft.Windows.Explorer",
                "Microsoft.OutlookForWindows_8wekyb3d8bbwe!Microsoft.OutlookforWindows"
            ]
        );
    }

    #[test]
    fn an_app_that_is_not_installed_is_skipped_not_invented() {
        let only_edge = [app("MSEdge", "Microsoft Edge", None)];
        assert!(pins_from_taskband(REAL_BLOB, &only_edge).is_empty());
        assert!(pins_from_taskband(&[], &vm_apps()).is_empty());
    }

    #[test]
    fn finds_text_at_either_alignment() {
        let mut odd = vec![0xAAu8];
        odd.extend("MSEdge".encode_utf16().flat_map(|u| u.to_le_bytes()));
        odd.extend([0, 0]);
        assert_eq!(utf16_strings(&odd), ["MSEdge"]);
        let mut even = "Notepad.lnk"
            .encode_utf16()
            .flat_map(|u| u.to_le_bytes())
            .collect::<Vec<u8>>();
        even.extend([0, 0]);
        let pins = pins_from_taskband(&even, &vm_apps());
        assert_eq!(pins, ["Microsoft.WindowsNotepad_8wekyb3d8bbwe!App"]);
    }

    #[test]
    fn a_dropped_program_with_a_start_menu_entry_pins_the_app() {
        let apps = [app(
            "Chrome",
            "Google Chrome",
            Some(r"C:\Apps\Chrome\chrome.exe"),
        )];
        assert_eq!(
            pin_for_target(r"c:\apps\chrome\CHROME.EXE", &apps),
            DropPin::Installed("Chrome".into())
        );
    }

    #[test]
    fn a_dropped_program_without_one_pins_its_path() {
        let pin = pin_for_target(r"C:\Tools\mytool.exe", &[]);
        assert_eq!(pin, DropPin::Path(r"path:C:\Tools\mytool.exe".into()));
        let DropPin::Path(id) = pin else { panic!() };
        let record = path_pin_record(&id).unwrap();
        assert_eq!(record.display_name, "mytool");
        assert_eq!(record.target_path.as_deref(), Some(r"C:\Tools\mytool.exe"));
        assert_eq!(record.app_id, id);
        assert_eq!(path_pin_record("MSEdge"), None);
    }

    #[test]
    fn insert_pin_places_moves_and_appends() {
        let pins: Vec<String> = ["A", "B", "C"].map(String::from).to_vec();
        assert_eq!(insert_pin(&pins, "X", Some("B")), ["A", "X", "B", "C"]);
        assert_eq!(insert_pin(&pins, "X", None), ["A", "B", "C", "X"]);
        assert_eq!(insert_pin(&pins, "C", Some("a")), ["C", "A", "B"]);
        assert_eq!(insert_pin(&pins, "B", Some("B")), ["A", "B", "C"]);
        assert_eq!(
            insert_pin(&pins, "X", Some("missing")),
            ["A", "B", "C", "X"]
        );
    }
}
