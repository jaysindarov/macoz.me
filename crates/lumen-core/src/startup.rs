//! Start-up programs. Explorer starts them at sign-in (Run keys, Startup folders); without Explorer (Full Shell
//! Mode) Lumen has to. Pure rules only; the registry and folder reading lives in `lumen-winapi::startup`.

/// Whether a `StartupApproved` value allows the item to run. The value is binary and the first byte says it:
/// an even number (02, 06) is enabled, an odd one (03) is disabled by the user in Settings or Task Manager. A
/// missing value means enabled.
pub fn approved(value: Option<&[u8]>) -> bool {
    value
        .and_then(|b| b.first())
        .map_or(true, |first| first & 1 == 0)
}

/// Folder entries that are never programs to start.
pub fn is_startup_file(name: &str) -> bool {
    let lower = name.to_ascii_lowercase();
    lower != "desktop.ini" && lower != "thumbs.db" && !lower.starts_with('.')
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn approved_follows_the_first_byte() {
        assert!(approved(None));
        assert!(approved(Some(&[0x02, 0, 0, 0])));
        assert!(approved(Some(&[0x06, 0, 0, 0])));
        assert!(!approved(Some(&[0x03, 0, 0, 0])));
        assert!(approved(Some(&[])));
    }

    #[test]
    fn folder_noise_is_skipped() {
        assert!(!is_startup_file("desktop.ini"));
        assert!(!is_startup_file("Desktop.INI"));
        assert!(is_startup_file("OneDrive.lnk"));
    }
}
