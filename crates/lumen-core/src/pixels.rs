//! Pixel format conversion — pure maths, no Win32.

/// Windows gives premultiplied BGRA; renderers and PNG want straight RGBA.
///
/// Icons whose source had no alpha channel come back with an all-zero alpha plane, which
/// would render as nothing at all. Treating that case as opaque is the standard fix.
pub fn bgra_to_rgba(mut pixels: Vec<u8>) -> Vec<u8> {
    let opaque = pixels.chunks_exact(4).all(|px| px[3] == 0);

    for px in pixels.chunks_exact_mut(4) {
        px.swap(0, 2); // BGRA -> RGBA

        if opaque {
            px[3] = 255;
            continue;
        }

        let alpha = px[3];
        if alpha != 0 && alpha != 255 {
            // Un-premultiply, saturating so a rounding error cannot wrap a channel.
            for channel in &mut px[..3] {
                *channel = ((*channel as u32 * 255) / alpha as u32).min(255) as u8;
            }
        }
    }
    pixels
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn swaps_blue_and_red() {
        assert_eq!(bgra_to_rgba(vec![10, 20, 30, 255]), vec![30, 20, 10, 255]);
    }

    #[test]
    fn an_all_zero_alpha_plane_is_treated_as_opaque() {
        let out = bgra_to_rgba(vec![10, 20, 30, 0, 40, 50, 60, 0]);
        assert_eq!(out, vec![30, 20, 10, 255, 60, 50, 40, 255]);
    }

    #[test]
    fn un_premultiplies_partial_alpha() {
        // Half-transparent white, premultiplied: 128,128,128,128 -> 255,255,255,128.
        assert_eq!(
            bgra_to_rgba(vec![128, 128, 128, 128]),
            vec![255, 255, 255, 128]
        );
    }

    #[test]
    fn leaves_fully_transparent_pixels_alone_when_others_are_visible() {
        let out = bgra_to_rgba(vec![0, 0, 0, 0, 128, 128, 128, 255]);
        assert_eq!(out, vec![0, 0, 0, 0, 128, 128, 128, 255]);
    }

    #[test]
    fn saturates_rather_than_wrapping_on_impossible_premultiplied_values() {
        // A channel brighter than its own alpha should clamp, not wrap to near zero.
        let out = bgra_to_rgba(vec![200, 200, 200, 100]);
        assert_eq!(out, vec![255, 255, 255, 100]);
    }
}
