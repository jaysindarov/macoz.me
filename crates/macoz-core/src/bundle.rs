//! The installer's payload: a flat archive appended to `macoz-setup.exe` (`plan.md` Phase 7).
//!
//! Layout of the finished file: `[setup exe][bundle][bundle length: u64 LE]["MACOZEND"]`. The
//! installer reads its own tail, so one `.exe` carries everything. Every file inside has its
//! SHA-256 stored and checked on unpack, and a name that could escape the install folder
//! (`..`, a drive letter, a leading slash) is refused.

use anyhow::{bail, Result};

use crate::sha256;

const MAGIC: &[u8; 8] = b"MACOZPK1";
const TAIL: &[u8; 8] = b"MACOZEND";

/// Pack named files. Names use `/` and are relative.
pub fn pack(files: &[(String, Vec<u8>)]) -> Vec<u8> {
    let mut out = Vec::new();
    out.extend(MAGIC);
    out.extend((files.len() as u32).to_le_bytes());
    for (name, data) in files {
        out.extend((name.len() as u16).to_le_bytes());
        out.extend(name.as_bytes());
        out.extend((data.len() as u64).to_le_bytes());
        out.extend(sha256::digest(data));
        out.extend(data);
    }
    out
}

/// A name that is safe to join onto an install folder.
pub fn safe_name(name: &str) -> bool {
    !name.is_empty()
        && !name.starts_with('/')
        && !name.contains('\\')
        && !name.contains(':')
        && name
            .split('/')
            .all(|part| !part.is_empty() && part != "." && part != "..")
}

pub fn unpack(bundle: &[u8]) -> Result<Vec<(String, Vec<u8>)>> {
    let mut at = 0usize;
    let mut take = |n: usize| -> Result<&[u8]> {
        let end = at.checked_add(n).filter(|e| *e <= bundle.len());
        let Some(end) = end else {
            bail!("the installer payload is cut short")
        };
        let s = &bundle[at..end];
        at = end;
        Ok(s)
    };
    if take(8)? != MAGIC {
        bail!("this is not a Macoz installer payload");
    }
    let count = u32::from_le_bytes(take(4)?.try_into()?) as usize;
    let mut files = Vec::with_capacity(count.min(1024));
    for _ in 0..count {
        let name_len = u16::from_le_bytes(take(2)?.try_into()?) as usize;
        let name = String::from_utf8(take(name_len)?.to_vec())?;
        if !safe_name(&name) {
            bail!("the payload has an unsafe file name: {name}");
        }
        let size = u64::from_le_bytes(take(8)?.try_into()?) as usize;
        let hash: [u8; 32] = take(32)?.try_into()?;
        let data = take(size)?.to_vec();
        if sha256::digest(&data) != hash {
            bail!("{name} is damaged (its checksum does not match)");
        }
        files.push((name, data));
    }
    Ok(files)
}

/// `exe` followed by `bundle` and the tail that lets [`find`] locate it.
pub fn append(exe: &[u8], bundle: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(exe.len() + bundle.len() + 16);
    out.extend(exe);
    out.extend(bundle);
    out.extend((bundle.len() as u64).to_le_bytes());
    out.extend(TAIL);
    out
}

/// The bundle at the end of a file, if there is one.
pub fn find(file: &[u8]) -> Option<&[u8]> {
    let n = file.len();
    if n < 16 || &file[n - 8..] != TAIL {
        return None;
    }
    let len = u64::from_le_bytes(file[n - 16..n - 8].try_into().ok()?) as usize;
    let start = (n - 16).checked_sub(len)?;
    Some(&file[start..n - 16])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sample() -> Vec<(String, Vec<u8>)> {
        vec![
            ("macoz-shell.exe".into(), vec![1, 2, 3]),
            ("assets/icon.png".into(), vec![9; 1000]),
        ]
    }

    #[test]
    fn round_trip() {
        let b = pack(&sample());
        assert_eq!(unpack(&b).unwrap(), sample());
    }

    #[test]
    fn appended_to_an_exe_it_can_be_found_again() {
        let exe = vec![0x4d, 0x5a, 0, 0, 7, 7, 7];
        let file = append(&exe, &pack(&sample()));
        assert_eq!(unpack(find(&file).unwrap()).unwrap(), sample());
        assert!(find(&exe).is_none(), "a plain exe has no payload");
        assert!(find(&[]).is_none());
    }

    #[test]
    fn damage_is_noticed() {
        let mut b = pack(&sample());
        let last = b.len() - 1;
        b[last] ^= 0xFF;
        assert!(unpack(&b).unwrap_err().to_string().contains("damaged"));
        assert!(unpack(&b[..b.len() - 500]).is_err(), "cut short");
        assert!(unpack(b"nonsense").is_err());
    }

    #[test]
    fn unsafe_names_are_refused() {
        for bad in [
            "../evil.dll",
            "/etc/x",
            "C:/x",
            "a\\b",
            "a/../b",
            "",
            "a//b",
        ] {
            assert!(!safe_name(bad), "{bad}");
            let b = pack(&[(bad.to_string(), vec![1])]);
            assert!(unpack(&b).is_err(), "{bad}");
        }
        assert!(safe_name("assets/x.png"));
    }
}
