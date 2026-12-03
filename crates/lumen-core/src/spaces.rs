//! Virtual desktops ("Spaces") as far as the public, stable surface goes
//! (`plan.md` Phase 5, `knowledge.md` §7.5).
//!
//! The list and current desktop come from the registry, switching is the documented
//! Ctrl+Win+arrow shortcut, and a window's desktop comes from the documented
//! `IVirtualDesktopManager`. Moving *other programs'* windows needs Windows' private interface,
//! whose layout changes between builds; that lives behind [`Support`].

/// A desktop's identity: the 16 bytes of its GUID, as Windows stores it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct DesktopId(pub [u8; 16]);

impl DesktopId {
    pub fn to_guid_string(self) -> String {
        let b = self.0;
        format!(
            "{:02X}{:02X}{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}-{:02X}{:02X}{:02X}{:02X}{:02X}{:02X}",
            b[3], b[2], b[1], b[0], b[5], b[4], b[7], b[6], b[8], b[9], b[10], b[11], b[12], b[13], b[14], b[15]
        )
    }
}

/// `VirtualDesktopIDs` is the desktops' GUIDs back to back, in order.
pub fn parse_ids(bytes: &[u8]) -> Vec<DesktopId> {
    bytes
        .chunks_exact(16)
        .map(|c| {
            let mut a = [0u8; 16];
            a.copy_from_slice(c);
            DesktopId(a)
        })
        .collect()
}

/// Index of `current` in `all`, if it is there.
pub fn index_of(all: &[DesktopId], current: &[u8]) -> Option<usize> {
    let cur = parse_ids(current).into_iter().next()?;
    all.iter().position(|d| *d == cur)
}

/// What Spaces can do on this PC. Decided once at start; when the build is not one we have a
/// shim for, everything that needs the private interface turns off and the UI hides it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Support {
    /// Nothing works (policy blocks it, or the registry layout is not there).
    None,
    /// List, current, switch and per-window desktop work; moving other windows does not.
    Basic,
    /// Everything, including moving other programs' windows (private interface matched).
    Full,
}

/// How many presses of Ctrl+Win+Left/Right reach `target` from `current`, and which key.
pub fn switch_presses(current: usize, target: usize) -> (bool, usize) {
    if target >= current {
        (true, target - current)
    } else {
        (false, current - target)
    }
}

/// The picture of one desktop for the Spaces bar. Windows on other desktops are cloaked and
/// capture blank, so each desktop keeps the composite taken the last time it was in front.
#[derive(Default)]
pub struct Composites {
    /// RGBA, width, height per desktop index.
    shots: Vec<Option<(Vec<u8>, u32, u32)>>,
}

impl Composites {
    pub fn store(&mut self, desktop: usize, rgba: Vec<u8>, w: u32, h: u32) {
        if self.shots.len() <= desktop {
            self.shots.resize(desktop + 1, None);
        }
        self.shots[desktop] = Some((rgba, w, h));
    }

    pub fn get(&self, desktop: usize) -> Option<&(Vec<u8>, u32, u32)> {
        self.shots.get(desktop).and_then(|s| s.as_ref())
    }

    /// Drop pictures for desktops that no longer exist.
    pub fn truncate(&mut self, count: usize) {
        self.shots.truncate(count);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_parse_in_order() {
        let mut bytes = vec![1u8; 16];
        bytes.extend([2u8; 16]);
        bytes.extend([9u8; 5]); // trailing junk is ignored
        let ids = parse_ids(&bytes);
        assert_eq!(ids.len(), 2);
        assert_eq!(index_of(&ids, &[2u8; 16]), Some(1));
        assert_eq!(index_of(&ids, &[7u8; 16]), None);
    }

    #[test]
    fn guid_text_swaps_the_first_groups() {
        let id = DesktopId([
            0x78, 0x56, 0x34, 0x12, 0xBC, 0x9A, 0xF0, 0xDE, 1, 2, 3, 4, 5, 6, 7, 8,
        ]);
        assert_eq!(id.to_guid_string(), "12345678-9ABC-DEF0-0102-030405060708");
    }

    #[test]
    fn switching_counts_presses() {
        assert_eq!(switch_presses(0, 2), (true, 2));
        assert_eq!(switch_presses(3, 1), (false, 2));
        assert_eq!(switch_presses(1, 1), (true, 0));
    }

    #[test]
    fn composites_survive_a_removed_desktop() {
        let mut c = Composites::default();
        c.store(2, vec![0; 4], 1, 1);
        assert!(c.get(2).is_some() && c.get(0).is_none());
        c.truncate(2);
        assert!(c.get(2).is_none());
    }
}
