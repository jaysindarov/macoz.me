//! Console helpers for Macoz's windowless programs.

/// Print to the console that started us, if there is one (a GUI-subsystem program has none of its
/// own). Harmless when started from Explorer or at sign-in.
pub fn attach_parent() {
    use windows_sys::Win32::System::Console::{AttachConsole, ATTACH_PARENT_PROCESS};
    // SAFETY: plain call; failure (no parent console) is fine.
    unsafe {
        AttachConsole(ATTACH_PARENT_PROCESS);
    }
}
