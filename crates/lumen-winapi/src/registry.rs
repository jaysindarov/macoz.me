//! Thin, safe registry reads. Writes that change system state must go through
//! `lumen_core::restore` so the previous value is recorded first (`knowledge.md` §11).

use winreg::enums::{HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_READ};
use winreg::RegKey;

#[derive(Clone, Copy, Debug)]
pub enum Root {
    LocalMachine,
    CurrentUser,
}

fn open(root: Root, subkey: &str) -> Option<RegKey> {
    let hive = match root {
        Root::LocalMachine => RegKey::predef(HKEY_LOCAL_MACHINE),
        Root::CurrentUser => RegKey::predef(HKEY_CURRENT_USER),
    };
    hive.open_subkey_with_flags(subkey, KEY_READ).ok()
}

/// Read a string value. `None` if the key, the value, or access is missing.
pub fn read_string(root: Root, subkey: &str, value: &str) -> Option<String> {
    open(root, subkey)?.get_value::<String, _>(value).ok()
}

/// Read a DWORD value.
pub fn read_u32(root: Root, subkey: &str, value: &str) -> Option<u32> {
    open(root, subkey)?.get_value::<u32, _>(value).ok()
}

/// Read a QWORD value.
pub fn read_u64(root: Root, subkey: &str, value: &str) -> Option<u64> {
    open(root, subkey)?.get_value::<u64, _>(value).ok()
}

/// Write a DWORD under `HKEY_CURRENT_USER`, creating the key if needed. For settings the user
/// is changing right now by clicking a control; automatic changes go through the restore ledger.
pub fn write_u32_current_user(subkey: &str, value: &str, data: u32) -> anyhow::Result<()> {
    use winreg::enums::KEY_SET_VALUE;
    let (key, _) =
        RegKey::predef(HKEY_CURRENT_USER).create_subkey_with_flags(subkey, KEY_SET_VALUE)?;
    key.set_value(value, &data)?;
    Ok(())
}

/// Does the key exist and can we open it for read?
pub fn key_exists(root: Root, subkey: &str) -> bool {
    open(root, subkey).is_some()
}

/// Number of immediate subkeys, or 0 when the key is missing or unreadable.
pub fn subkey_count(root: Root, subkey: &str) -> usize {
    open(root, subkey)
        .map(|k| k.enum_keys().count())
        .unwrap_or(0)
}

/// Names of the immediate subkeys, or an empty list when the key is missing or unreadable.
pub fn subkey_names(root: Root, subkey: &str) -> Vec<String> {
    open(root, subkey)
        .map(|k| k.enum_keys().filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// Read a binary value.
pub fn read_binary(root: Root, subkey: &str, value: &str) -> Option<Vec<u8>> {
    open(root, subkey)?
        .get_raw_value(value)
        .ok()
        .map(|v| v.bytes)
}

/// Write a binary value under `HKEY_CURRENT_USER`. Lumen never writes machine-wide keys.
///
/// Callers that change user-visible state must have recorded the old value in the restore
/// ledger first (`knowledge.md` §11.2); restoring an already-recorded value is the exception.
pub fn write_binary_current_user(subkey: &str, value: &str, bytes: &[u8]) -> anyhow::Result<()> {
    use winreg::enums::{RegType, KEY_SET_VALUE};
    let key = RegKey::predef(HKEY_CURRENT_USER)
        .open_subkey_with_flags(subkey, KEY_SET_VALUE)
        .map_err(|e| anyhow::anyhow!("opening HKCU\\{subkey} for writing: {e}"))?;
    key.set_raw_value(
        value,
        &winreg::RegValue {
            bytes: bytes.to_vec(),
            vtype: RegType::REG_BINARY,
        },
    )
    .map_err(|e| anyhow::anyhow!("writing HKCU\\{subkey}\\{value}: {e}"))
}

/// Read a value with its type, for the restore ledger. Only DWORD, string and binary are kept;
/// anything else reads as absent.
pub fn read_typed(key: &str, value: &str) -> Option<lumen_core::restore::RegData> {
    use lumen_core::restore::RegData;
    use winreg::enums::RegType;
    let raw = open(Root::CurrentUser, key)?.get_raw_value(value).ok()?;
    match raw.vtype {
        RegType::REG_DWORD if raw.bytes.len() == 4 => Some(RegData::Dword(u32::from_le_bytes([
            raw.bytes[0],
            raw.bytes[1],
            raw.bytes[2],
            raw.bytes[3],
        ]))),
        RegType::REG_SZ | RegType::REG_EXPAND_SZ => {
            let units: Vec<u16> = raw
                .bytes
                .chunks_exact(2)
                .map(|c| u16::from_le_bytes([c[0], c[1]]))
                .collect();
            Some(RegData::Text(
                String::from_utf16_lossy(&units)
                    .trim_end_matches('\0')
                    .to_string(),
            ))
        }
        RegType::REG_BINARY => Some(RegData::Binary(raw.bytes)),
        _ => None,
    }
}

/// Write a typed value under HKCU, creating the key. Callers record the old value in the restore
/// ledger first.
pub fn write_typed(
    key: &str,
    value: &str,
    data: &lumen_core::restore::RegData,
) -> anyhow::Result<()> {
    use lumen_core::restore::RegData;
    use winreg::enums::{RegType, KEY_SET_VALUE};
    let (k, _) = RegKey::predef(HKEY_CURRENT_USER)
        .create_subkey_with_flags(key, KEY_SET_VALUE)
        .map_err(|e| anyhow::anyhow!("opening HKCU\\{key} for writing: {e}"))?;
    let res = match data {
        RegData::Dword(v) => k.set_value(value, v),
        RegData::Text(t) => k.set_value(value, t),
        RegData::Binary(b) => k.set_raw_value(
            value,
            &winreg::RegValue {
                bytes: b.clone(),
                vtype: RegType::REG_BINARY,
            },
        ),
    };
    res.map_err(|e| anyhow::anyhow!("writing HKCU\\{key}\\{value}: {e}"))
}

/// Delete a value under HKCU (a missing one counts as done).
pub fn delete_value(key: &str, value: &str) -> anyhow::Result<()> {
    use winreg::enums::KEY_SET_VALUE;
    let Ok(k) = RegKey::predef(HKEY_CURRENT_USER).open_subkey_with_flags(key, KEY_SET_VALUE) else {
        return Ok(());
    };
    match k.delete_value(value) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(anyhow::anyhow!("deleting HKCU\\{key}\\{value}: {e}")),
    }
}

/// Delete a whole key (and everything under it) in HKCU. A missing key counts as done.
pub fn delete_key_tree(key: &str) -> anyhow::Result<()> {
    match RegKey::predef(HKEY_CURRENT_USER).delete_subkey_all(key) {
        Ok(()) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(anyhow::anyhow!("deleting HKCU\\{key}: {e}")),
    }
}
