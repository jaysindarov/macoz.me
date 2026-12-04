//! Explorer's saved taskbar settings (`StuckRects3`), as bytes.
//!
//! `HKCU\Software\Microsoft\Windows\CurrentVersion\Explorer\StuckRects3`, value `Settings`, is
//! where Explorer persists the taskbar's position and behaviour. Byte 8 holds the behaviour
//! flags; bit 0 is auto-hide (`0x03` = auto-hide, `0x02` = always shown). The layout is
//! undocumented but stable across Windows 10 and 11, and widely relied on.
//!
//! Why Macoz touches it (`knowledge.md` §18): `ABM_SETSTATE` changes the live taskbar, but
//! Explorer persists that change on its own schedule. On the first Windows run, Macoz
//! restored auto-hide to off, the live state confirmed it, and when Explorer later restarted
//! for an unrelated reason it reloaded an older saved "on". A restore that does not survive an
//! Explorer restart or the next sign-in is not a restore, so restore also writes this bit.

/// Offset of the behaviour-flags byte.
pub const FLAGS_OFFSET: usize = 8;
/// Auto-hide bit within the flags byte.
pub const AUTOHIDE_BIT: u8 = 0x01;

/// Is auto-hide set in these saved settings? `None` if the blob is too short to be valid.
pub fn autohide(settings: &[u8]) -> Option<bool> {
    settings.get(FLAGS_OFFSET).map(|b| b & AUTOHIDE_BIT != 0)
}

/// The same settings with only the auto-hide bit changed. `None` if the blob is too short.
pub fn with_autohide(settings: &[u8], on: bool) -> Option<Vec<u8>> {
    let mut out = settings.to_vec();
    let flags = out.get_mut(FLAGS_OFFSET)?;
    if on {
        *flags |= AUTOHIDE_BIT;
    } else {
        *flags &= !AUTOHIDE_BIT;
    }
    Some(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The exact `Settings` value read from the test VM while auto-hide was (wrongly) on.
    const OBSERVED_AUTOHIDE_ON: [u8; 48] = [
        0x30, 0x00, 0x00, 0x00, 0xFE, 0xFF, 0xFF, 0xFF, 0x03, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00,
        0x00, 0x30, 0x00, 0x00, 0x00, 0x30, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0xD0, 0x02,
        0x00, 0x00, 0x00, 0x04, 0x00, 0x00, 0x00, 0x03, 0x00, 0x00, 0x60, 0x00, 0x00, 0x00, 0x01,
        0x00, 0x00, 0x00,
    ];

    #[test]
    fn reads_the_observed_value_as_auto_hide_on() {
        assert_eq!(autohide(&OBSERVED_AUTOHIDE_ON), Some(true));
    }

    #[test]
    fn turning_auto_hide_off_changes_only_that_bit() {
        let off = with_autohide(&OBSERVED_AUTOHIDE_ON, false).unwrap();
        assert_eq!(off[FLAGS_OFFSET], 0x02);
        assert_eq!(autohide(&off), Some(false));
        let differing: Vec<usize> = (0..off.len())
            .filter(|&i| off[i] != OBSERVED_AUTOHIDE_ON[i])
            .collect();
        assert_eq!(
            differing,
            vec![FLAGS_OFFSET],
            "position, size and monitor bytes untouched"
        );
    }

    #[test]
    fn round_trips() {
        let off = with_autohide(&OBSERVED_AUTOHIDE_ON, false).unwrap();
        assert_eq!(
            with_autohide(&off, true).unwrap(),
            OBSERVED_AUTOHIDE_ON.to_vec()
        );
    }

    #[test]
    fn a_truncated_blob_is_left_alone() {
        assert_eq!(autohide(&[0x30, 0, 0]), None);
        assert_eq!(with_autohide(&[0x30, 0, 0], false), None);
    }
}
