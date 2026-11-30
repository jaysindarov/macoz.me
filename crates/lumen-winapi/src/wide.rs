//! UTF-16 helpers. Win32 wants NUL-terminated wide strings everywhere.

/// Convert to a NUL-terminated UTF-16 buffer. Keep the returned `Vec` alive for as long
/// as Win32 holds the pointer.
pub fn to_wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Copy `s` into a fixed-size wide buffer, truncating and always NUL-terminating.
pub fn copy_into(dst: &mut [u16], s: &str) {
    let src: Vec<u16> = s.encode_utf16().collect();
    let n = src.len().min(dst.len().saturating_sub(1));
    dst[..n].copy_from_slice(&src[..n]);
    dst[n] = 0;
}
