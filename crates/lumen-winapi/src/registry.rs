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
