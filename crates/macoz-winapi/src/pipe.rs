//! The named pipe the bar SDK talks over (`macoz_core::sdk`).
//!
//! Overlapped I/O, so one thread can wait for "data arrived" *and* "something to send" at once;
//! with an ordinary synchronous handle a pending read blocks every write on it. Only the current
//! user (and SYSTEM) may open the pipe, and remote clients are refused.

use anyhow::{bail, Result};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, LocalFree, ERROR_BROKEN_PIPE, ERROR_IO_PENDING, ERROR_NO_DATA,
    ERROR_PIPE_CONNECTED, HANDLE, INVALID_HANDLE_VALUE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::Authorization::{
    ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
};
use windows_sys::Win32::Security::SECURITY_ATTRIBUTES;
use windows_sys::Win32::Storage::FileSystem::{
    ReadFile, WriteFile, FILE_FLAG_OVERLAPPED, PIPE_ACCESS_DUPLEX,
};
use windows_sys::Win32::System::Pipes::{
    ConnectNamedPipe, CreateNamedPipeW, GetNamedPipeClientProcessId, PIPE_READMODE_BYTE,
    PIPE_REJECT_REMOTE_CLIENTS, PIPE_TYPE_BYTE, PIPE_UNLIMITED_INSTANCES, PIPE_WAIT,
};
use windows_sys::Win32::System::Threading::{
    CreateEventW, SetEvent, WaitForMultipleObjects, WaitForSingleObject,
};
use windows_sys::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

use crate::wide::to_wide;

/// An event one thread sets to wake another out of `Conn::wait` or `accept`.
pub struct Wake(isize);

// SAFETY: an event handle may be used and signalled from any thread.
unsafe impl Send for Wake {}
unsafe impl Sync for Wake {}

impl Wake {
    pub fn new() -> Result<Self> {
        // SAFETY: plain event creation (auto-reset, initially not set).
        let h = unsafe { CreateEventW(std::ptr::null(), 0, 0, std::ptr::null()) };
        if h.is_null() {
            bail!("CreateEventW failed");
        }
        Ok(Self(h as isize))
    }

    pub fn set(&self) {
        // SAFETY: our own live event.
        unsafe {
            SetEvent(self.0 as HANDLE);
        }
    }
}

impl Drop for Wake {
    fn drop(&mut self) {
        // SAFETY: our own handle, closed once.
        unsafe {
            CloseHandle(self.0 as HANDLE);
        }
    }
}

/// One connected client.
pub struct Conn {
    handle: isize,
    read_event: isize,
    write_event: isize,
    buf: Box<[u8; 4096]>,
    read_ov: Box<OVERLAPPED>,
    reading: bool,
}

// SAFETY: the handles are used by one thread at a time (the connection's own).
unsafe impl Send for Conn {}

pub enum Wait {
    Data(Vec<u8>),
    Woken,
    Timeout,
    Closed,
}

fn event() -> Result<isize> {
    // SAFETY: plain manual-reset event creation.
    let h = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
    if h.is_null() {
        bail!("CreateEventW failed");
    }
    Ok(h as isize)
}

/// Wait for a client to connect to `name`. Returns `None` when `stop` is set first.
pub fn accept(name: &str, stop: &Wake) -> Result<Option<Conn>> {
    let wide = to_wide(name);
    // Only the owner of the creating process and SYSTEM; no one else, no network.
    let sddl = to_wide("D:P(A;;GA;;;OW)(A;;GA;;;SY)");
    // SAFETY: standard pipe creation; the descriptor is freed after the pipe copies it, every other
    // handle is closed on every path out.
    unsafe {
        let mut sd = std::ptr::null_mut();
        if ConvertStringSecurityDescriptorToSecurityDescriptorW(
            sddl.as_ptr(),
            SDDL_REVISION_1,
            &mut sd,
            std::ptr::null_mut(),
        ) == 0
        {
            bail!("could not build the pipe's access list");
        }
        let sa = SECURITY_ATTRIBUTES {
            nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: sd,
            bInheritHandle: 0,
        };
        let handle = CreateNamedPipeW(
            wide.as_ptr(),
            PIPE_ACCESS_DUPLEX | FILE_FLAG_OVERLAPPED,
            PIPE_TYPE_BYTE | PIPE_READMODE_BYTE | PIPE_WAIT | PIPE_REJECT_REMOTE_CLIENTS,
            PIPE_UNLIMITED_INSTANCES,
            64 * 1024,
            64 * 1024,
            0,
            &sa,
        );
        LocalFree(sd as _);
        if handle == INVALID_HANDLE_VALUE {
            bail!("CreateNamedPipeW failed ({})", GetLastError());
        }
        let connect_event = event()?;
        let mut ov: OVERLAPPED = std::mem::zeroed();
        ov.hEvent = connect_event as HANDLE;
        let ok = ConnectNamedPipe(handle, &mut ov);
        let err = if ok == 0 { GetLastError() } else { 0 };
        let connected = if err == ERROR_PIPE_CONNECTED || ok != 0 {
            true
        } else if err == ERROR_IO_PENDING {
            let handles = [connect_event as HANDLE, stop.0 as HANDLE];
            let r = WaitForMultipleObjects(2, handles.as_ptr(), 0, u32::MAX);
            if r == WAIT_OBJECT_0 {
                true
            } else {
                CancelIoEx(handle, &ov);
                false
            }
        } else {
            CloseHandle(connect_event as HANDLE);
            CloseHandle(handle);
            bail!("ConnectNamedPipe failed ({err})");
        };
        CloseHandle(connect_event as HANDLE);
        if !connected {
            CloseHandle(handle);
            return Ok(None);
        }
        Ok(Some(Conn {
            handle: handle as isize,
            read_event: event()?,
            write_event: event()?,
            buf: Box::new([0; 4096]),
            read_ov: Box::new(std::mem::zeroed()),
            reading: false,
        }))
    }
}

impl Conn {
    /// The process id of the program on the other end.
    pub fn client_pid(&self) -> u32 {
        let mut pid = 0u32;
        // SAFETY: our own connected pipe handle; `pid` is a local out-parameter.
        unsafe {
            GetNamedPipeClientProcessId(self.handle as HANDLE, &mut pid);
        }
        pid
    }

    /// Wait up to `timeout_ms` for data from the client, or for `wake`.
    pub fn wait(&mut self, wake: &Wake, timeout_ms: u32) -> Result<Wait> {
        // SAFETY: overlapped read on our handle with buffers owned by `self`, which outlive the
        // operation (a pending read is cancelled in `Drop` before they are freed).
        unsafe {
            if !self.reading {
                *self.read_ov = std::mem::zeroed();
                self.read_ov.hEvent = self.read_event as HANDLE;
                let ok = ReadFile(
                    self.handle as HANDLE,
                    self.buf.as_mut_ptr().cast(),
                    self.buf.len() as u32,
                    std::ptr::null_mut(),
                    &mut *self.read_ov,
                );
                if ok == 0 {
                    let err = GetLastError();
                    if err == ERROR_BROKEN_PIPE || err == ERROR_NO_DATA {
                        return Ok(Wait::Closed);
                    }
                    if err != ERROR_IO_PENDING {
                        bail!("ReadFile failed ({err})");
                    }
                }
                self.reading = true;
            }
            let handles = [self.read_event as HANDLE, wake.0 as HANDLE];
            let r = WaitForMultipleObjects(2, handles.as_ptr(), 0, timeout_ms);
            if r == WAIT_TIMEOUT {
                return Ok(Wait::Timeout);
            }
            if r == WAIT_OBJECT_0 {
                self.reading = false;
                let mut n = 0u32;
                if GetOverlappedResult(self.handle as HANDLE, &*self.read_ov, &mut n, 0) == 0 {
                    return Ok(Wait::Closed);
                }
                if n == 0 {
                    return Ok(Wait::Closed);
                }
                return Ok(Wait::Data(self.buf[..n as usize].to_vec()));
            }
            Ok(Wait::Woken)
        }
    }

    /// Send all of `bytes`, giving up after two seconds (a client that does not read is cut off).
    pub fn send(&mut self, bytes: &[u8]) -> Result<()> {
        // SAFETY: overlapped write from a slice that outlives the wait below.
        unsafe {
            let mut ov: OVERLAPPED = std::mem::zeroed();
            ov.hEvent = self.write_event as HANDLE;
            let ok = WriteFile(
                self.handle as HANDLE,
                bytes.as_ptr().cast(),
                bytes.len() as u32,
                std::ptr::null_mut(),
                &mut ov,
            );
            if ok == 0 {
                let err = GetLastError();
                if err != ERROR_IO_PENDING {
                    bail!("WriteFile failed ({err})");
                }
                if WaitForSingleObject(self.write_event as HANDLE, 2000) != WAIT_OBJECT_0 {
                    CancelIoEx(self.handle as HANDLE, &ov);
                    bail!("the plugin did not read its messages");
                }
            }
            let mut n = 0u32;
            if GetOverlappedResult(self.handle as HANDLE, &ov, &mut n, 0) == 0
                || n as usize != bytes.len()
            {
                bail!("short write to the plugin");
            }
        }
        Ok(())
    }
}

impl Drop for Conn {
    fn drop(&mut self) {
        // SAFETY: our own handles, closed once; a pending read is cancelled and finished first so
        // the kernel never writes into freed memory.
        unsafe {
            if self.reading {
                CancelIoEx(self.handle as HANDLE, &*self.read_ov);
                let mut n = 0u32;
                GetOverlappedResult(self.handle as HANDLE, &*self.read_ov, &mut n, 1);
            }
            CloseHandle(self.handle as HANDLE);
            CloseHandle(self.read_event as HANDLE);
            CloseHandle(self.write_event as HANDLE);
        }
    }
}
