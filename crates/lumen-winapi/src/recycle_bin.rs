//! The Recycle Bin, for the dock's Trash item: how full it is, when that changes, opening
//! and emptying it.

use std::ptr::{null, null_mut};

use anyhow::{bail, Result};
use windows_sys::Win32::UI::Shell::Common::ITEMIDLIST;
use windows_sys::Win32::UI::Shell::{
    FOLDERID_RecycleBinFolder, ILFree, SHCNRF_InterruptLevel, SHCNRF_ShellLevel,
    SHChangeNotifyDeregister, SHChangeNotifyEntry, SHChangeNotifyRegister, SHEmptyRecycleBinW,
    SHGetKnownFolderIDList, SHQueryRecycleBinW, SHCNE_ALLEVENTS, SHQUERYRBINFO,
};
use windows_sys::Win32::UI::WindowsAndMessaging::WM_APP;

use crate::handle::OwnedWindow;

/// The Recycle Bin's shell parsing name, for its icon (which the shell draws full or empty).
pub const PARSING_NAME: &str = "::{645FF040-5081-101B-9F08-00AA002F954E}";

/// Posted to the watching window whenever the shell reports a change in the Recycle Bin.
pub const WM_RECYCLE_BIN_CHANGED: u32 = WM_APP + 4;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct RecycleBinState {
    pub items: u64,
    pub bytes: u64,
}

impl RecycleBinState {
    pub fn is_empty(&self) -> bool {
        self.items == 0
    }
}

/// How much is in the Recycle Bin across all drives.
pub fn query() -> Result<RecycleBinState> {
    // SAFETY: `info` is a local out-parameter with `cbSize` set as the API requires.
    unsafe {
        let mut info: SHQUERYRBINFO = std::mem::zeroed();
        info.cbSize = std::mem::size_of::<SHQUERYRBINFO>() as u32;
        let hr = SHQueryRecycleBinW(null(), &mut info);
        if hr < 0 {
            bail!("SHQueryRecycleBinW failed: {hr:#x}");
        }
        Ok(RecycleBinState {
            items: info.i64NumItems.max(0) as u64,
            bytes: info.i64Size.max(0) as u64,
        })
    }
}

/// Open the Recycle Bin in File Explorer, without waiting for it.
pub fn open_detached() {
    crate::apps::shell_open_detached("shell:RecycleBinFolder".to_string());
}

/// Empty the Recycle Bin on a short-lived thread. Windows asks the user to confirm first and
/// shows its own progress; nothing is deleted if they say no.
pub fn empty_detached() {
    let spawned = std::thread::Builder::new()
        .name("lumen-empty-bin".into())
        .spawn(|| {
            // SAFETY: null window and root path mean "all drives, ownerless confirmation".
            let hr = unsafe { SHEmptyRecycleBinW(null_mut(), null(), 0) };
            // E_UNEXPECTED / cancelled confirmations come back as failures; neither is ours.
            tracing::info!(hr = format!("{hr:#x}"), "empty recycle bin finished");
        });
    if let Err(err) = spawned {
        tracing::warn!(error = %err, "could not start the empty-recycle-bin thread");
    }
}

/// Shell change notifications for the Recycle Bin, posted to a window as
/// `WM_RECYCLE_BIN_CHANGED`. Deregistered on drop.
pub struct RecycleBinWatch {
    id: u32,
    pidl: *mut ITEMIDLIST,
}

impl RecycleBinWatch {
    pub fn start(window: &impl OwnedWindow) -> Result<Self> {
        let hwnd = window.raw_hwnd().0;
        // SAFETY: the PIDL is allocated by the shell, kept alive for the registration's
        // lifetime and freed in `Drop`; the entry array outlives the call.
        unsafe {
            let mut pidl: *mut ITEMIDLIST = null_mut();
            let hr = SHGetKnownFolderIDList(&FOLDERID_RecycleBinFolder, 0, null_mut(), &mut pidl);
            if hr < 0 || pidl.is_null() {
                bail!("no PIDL for the Recycle Bin: {hr:#x}");
            }
            let entry = SHChangeNotifyEntry {
                pidl,
                fRecursive: 1,
            };
            let id = SHChangeNotifyRegister(
                hwnd,
                SHCNRF_ShellLevel | SHCNRF_InterruptLevel,
                SHCNE_ALLEVENTS as i32,
                WM_RECYCLE_BIN_CHANGED,
                1,
                &entry,
            );
            if id == 0 {
                ILFree(pidl);
                bail!("SHChangeNotifyRegister refused the Recycle Bin");
            }
            Ok(Self { id, pidl })
        }
    }
}

impl Drop for RecycleBinWatch {
    fn drop(&mut self) {
        // SAFETY: our own registration and PIDL, released once.
        unsafe {
            SHChangeNotifyDeregister(self.id);
            ILFree(self.pidl);
        }
    }
}
