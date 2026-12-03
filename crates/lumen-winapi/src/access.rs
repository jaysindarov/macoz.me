//! What Windows says about accessibility (`plan.md` Phase 6): high contrast and "Animation
//! effects". Lumen's own surfaces follow both.

use windows_sys::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    SystemParametersInfoW, SPI_GETCLIENTAREAANIMATION, SPI_GETHIGHCONTRAST,
};

/// Is a high-contrast theme on?
pub fn high_contrast() -> bool {
    // SAFETY: `hc` is a local out-struct with its size set as the call requires.
    unsafe {
        let mut hc: HIGHCONTRASTW = std::mem::zeroed();
        hc.cbSize = std::mem::size_of::<HIGHCONTRASTW>() as u32;
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            hc.cbSize,
            &mut hc as *mut _ as *mut _,
            0,
        ) != 0
            && hc.dwFlags & HCF_HIGHCONTRASTON != 0
    }
}

/// Is Windows' "Animation effects" switch on? Unreadable counts as on.
pub fn animations_enabled() -> bool {
    let mut on: i32 = 1;
    // SAFETY: a local BOOL out-parameter.
    unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            &mut on as *mut i32 as *mut _,
            0,
        );
    }
    on != 0
}
