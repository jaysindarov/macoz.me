//! Windows Search (`SystemIndex`) through OLE DB — `plan.md` Phase 4, the Files provider.
//!
//! One `IndexQuery` holds a session to the indexer for as long as it lives, so a query costs only
//! the SQL round trip. It belongs to the thread (COM apartment) that opened it.
//!
//! Failure to open is how "the Windows Search service is stopped or disabled" shows up, and the
//! caller turns that into an offer to turn indexing on rather than an empty list.

use std::ffi::c_void;
use std::mem::{offset_of, size_of};

use anyhow::{anyhow, Context, Result};
use windows::core::{Interface, GUID, PCWSTR};
use windows::Win32::System::Com::{
    CLSIDFromProgID, CoCreateInstance, CoTaskMemFree, CLSCTX_INPROC_SERVER,
};
use windows::Win32::System::Search::{
    IAccessor, ICommand, ICommandText, IDBCreateCommand, IDBCreateSession, IDBInitialize, IRowset,
    DBACCESSOR_ROWDATA, DBBINDING, DBMEMOWNER_PROVIDEROWNED, DBPART_LENGTH, DBPART_STATUS,
    DBPART_VALUE, DBTYPE_BYREF, DBTYPE_WSTR, HACCESSOR,
};

/// `DBGUID_DEFAULT`: let the provider pick the command dialect.
const DBGUID_DEFAULT: GUID = GUID::from_u128(0xc8b521fb_5cf3_11ce_ade5_00aa0044773d);

/// One row as the accessor lays it out: two string columns, each a status, a length in bytes and a
/// pointer owned by the provider.
#[repr(C)]
struct Row {
    status0: u32,
    len0: usize,
    val0: *const u16,
    status1: u32,
    len1: usize,
    val1: *const u16,
}

/// A live connection to the Windows Search indexer.
pub struct IndexQuery {
    commands: IDBCreateCommand,
}

impl IndexQuery {
    /// Connect. The calling thread must be in a COM apartment (`ComApartment::enter`).
    pub fn open() -> Result<Self> {
        // SAFETY: plain COM activation of Microsoft's own data source; results are checked.
        unsafe {
            let clsid = CLSIDFromProgID(windows::core::w!("Search.CollatorDSO"))
                .context("Windows Search is not installed")?;
            let source: IDBInitialize = CoCreateInstance(&clsid, None, CLSCTX_INPROC_SERVER)
                .context("could not create the Windows Search data source")?;
            source.Initialize().context(
                "could not connect to the Windows Search service (stopped or disabled?)",
            )?;
            let sessions: IDBCreateSession = source.cast()?;
            let session = sessions
                .CreateSession(None, &IDBCreateCommand::IID)
                .context("could not open a Windows Search session")?;
            let commands: IDBCreateCommand = session.cast()?;
            Ok(Self { commands })
        }
    }

    /// Run `sql` (columns: a path, then a type) and return up to `limit` rows.
    pub fn run(&self, sql: &str, limit: usize) -> Result<Vec<(String, String)>> {
        // SAFETY: every pointer handed to OLE DB points at memory that outlives the call; the
        // row buffer matches the bindings (`Row`), and rows/handles are released before return.
        unsafe {
            let command = self
                .commands
                .CreateCommand(None, &ICommandText::IID)
                .context("could not create a search command")?;
            let text: ICommandText = command.cast()?;
            let wide: Vec<u16> = sql.encode_utf16().chain(Some(0)).collect();
            text.SetCommandText(&DBGUID_DEFAULT, PCWSTR(wide.as_ptr()))
                .context("could not set the search text")?;
            let mut rowset: Option<windows::core::IUnknown> = None;
            let hr = text.cast::<ICommand>()?.Execute(
                None::<&windows::core::IUnknown>,
                &IRowset::IID,
                None,
                None,
                Some(&mut rowset),
            );
            hr.map_err(|e| anyhow!("the search query failed: {e}"))?;
            let rowset: IRowset = rowset
                .ok_or_else(|| anyhow!("the search returned no rowset"))?
                .cast()?;
            let accessor: IAccessor = rowset.cast()?;

            let column = |ordinal: usize, status: usize, len: usize, val: usize| DBBINDING {
                iOrdinal: ordinal,
                obStatus: status,
                obLength: len,
                obValue: val,
                dwPart: (DBPART_VALUE.0 | DBPART_LENGTH.0 | DBPART_STATUS.0) as u32,
                dwMemOwner: DBMEMOWNER_PROVIDEROWNED.0 as u32,
                wType: (DBTYPE_WSTR.0 | DBTYPE_BYREF.0) as u16,
                ..Default::default()
            };
            let bindings = [
                column(
                    1,
                    offset_of!(Row, status0),
                    offset_of!(Row, len0),
                    offset_of!(Row, val0),
                ),
                column(
                    2,
                    offset_of!(Row, status1),
                    offset_of!(Row, len1),
                    offset_of!(Row, val1),
                ),
            ];
            let mut handle = HACCESSOR::default();
            accessor
                .CreateAccessor(
                    DBACCESSOR_ROWDATA.0 as u32,
                    bindings.len(),
                    bindings.as_ptr(),
                    size_of::<Row>(),
                    &mut handle,
                    None,
                )
                .context("could not describe the search columns")?;

            let mut out = Vec::new();
            'rows: while out.len() < limit {
                const BATCH: usize = 16;
                let mut obtained = 0usize;
                // The provider allocates the handle array when the pointer starts out null.
                let mut slots: [*mut usize; BATCH] = [std::ptr::null_mut(); BATCH];
                let _ = rowset.GetNextRows(0, 0, &mut obtained, &mut slots);
                let handles = slots[0];
                if obtained == 0 || handles.is_null() {
                    break;
                }
                for i in 0..obtained {
                    let hrow = *handles.add(i);
                    let mut row = std::mem::zeroed::<Row>();
                    if rowset
                        .GetData(hrow, handle, (&mut row as *mut Row).cast::<c_void>())
                        .is_ok()
                    {
                        let a = read(row.status0, row.val0);
                        let b = read(row.status1, row.val1);
                        if let Some(path) = a {
                            if out.len() < limit {
                                out.push((path, b.unwrap_or_default()));
                            }
                        }
                    }
                    if out.len() >= limit {
                        let _ = rowset.ReleaseRows(
                            obtained,
                            handles,
                            std::ptr::null(),
                            std::ptr::null_mut(),
                            std::ptr::null_mut(),
                        );
                        CoTaskMemFree(Some(handles as *const c_void));
                        break 'rows;
                    }
                }
                let _ = rowset.ReleaseRows(
                    obtained,
                    handles,
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                );
                CoTaskMemFree(Some(handles as *const c_void));
            }
            let _ = accessor.ReleaseAccessor(handle, None);
            Ok(out)
        }
    }
}

/// A provider-owned NUL-terminated string, if the column had a value (`DBSTATUS_S_OK` = 0).
///
/// # Safety
/// `val` must be null or point at a NUL-terminated UTF-16 string that is alive for the call.
unsafe fn read(status: u32, val: *const u16) -> Option<String> {
    if status != 0 || val.is_null() {
        return None;
    }
    let mut len = 0;
    while *val.add(len) != 0 {
        len += 1;
    }
    Some(String::from_utf16_lossy(std::slice::from_raw_parts(
        val, len,
    )))
}

/// Is the Windows Search service running? A stopped or disabled service is the common reason
/// for an empty file list.
pub fn service_running() -> bool {
    use windows::Win32::System::Services::{
        CloseServiceHandle, OpenSCManagerW, OpenServiceW, QueryServiceStatus, SC_MANAGER_CONNECT,
        SERVICE_QUERY_STATUS, SERVICE_RUNNING, SERVICE_STATUS,
    };
    // SAFETY: handles are closed on every path; the status struct is ours.
    unsafe {
        let Ok(scm) = OpenSCManagerW(None, None, SC_MANAGER_CONNECT) else {
            return false;
        };
        let mut running = false;
        if let Ok(svc) = OpenServiceW(scm, windows::core::w!("WSearch"), SERVICE_QUERY_STATUS) {
            let mut st = SERVICE_STATUS::default();
            if QueryServiceStatus(svc, &mut st).is_ok() {
                running = st.dwCurrentState == SERVICE_RUNNING;
            }
            let _ = CloseServiceHandle(svc);
        }
        let _ = CloseServiceHandle(scm);
        running
    }
}
