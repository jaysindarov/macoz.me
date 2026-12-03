//! Package identity: whether this process has one, and whether the Lumen test/release package
//! is installed so the shell can start the panels process through it.
//!
//! `UserNotificationListener` works only for a process with package identity, and a process
//! only gets one when it is started through its package (`knowledge.md` #37).

/// The package family name of the installed Lumen package, if any.
pub fn installed_family_name() -> Option<String> {
    use windows::Management::Deployment::PackageManager;
    let manager = PackageManager::new().ok()?;
    // An empty user id means "the current user".
    let packages = manager
        .FindPackagesByUserSecurityId(&windows::core::HSTRING::new())
        .ok()?;
    packages
        .into_iter()
        .filter_map(|p| p.Id().ok())
        .find(|id| id.Name().is_ok_and(|n| n == "Lumen.Shell"))
        .and_then(|id| id.FamilyName().ok())
        .map(|f| f.to_string())
}

/// The shell address that starts the panels process with its package identity.
pub fn panels_launch_target(family: &str) -> String {
    format!("{family}!LumenPanels")
}

/// The full package name of *this* process, `None` when it runs unpackaged.
pub fn current_package_full_name() -> Option<String> {
    use windows_sys::Win32::Storage::Packaging::Appx::GetCurrentPackageFullName;
    // SAFETY: the first call reports the needed length (and fails with "no package" when there
    // is none); the second fills a buffer of exactly that length.
    unsafe {
        let mut len = 0u32;
        GetCurrentPackageFullName(&mut len, std::ptr::null_mut());
        if len == 0 {
            return None;
        }
        let mut buf = vec![0u16; len as usize];
        if GetCurrentPackageFullName(&mut len, buf.as_mut_ptr()) != 0 {
            return None;
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        Some(String::from_utf16_lossy(&buf[..end]))
    }
}
