//! Hotkey text such as `ctrl+space` as Windows wants it: modifier bits and a virtual-key code.

/// `RegisterHotKey` modifier bits.
pub const MOD_ALT: u32 = 1;
pub const MOD_CONTROL: u32 = 2;
pub const MOD_SHIFT: u32 = 4;
pub const MOD_WIN: u32 = 8;

/// Parse `ctrl+alt+k`, `win+space`, `ctrl+f12`. One key plus at least one modifier (a bare key
/// would swallow typing everywhere). `None` for anything else.
pub fn parse_hotkey(text: &str) -> Option<(u32, u32)> {
    let mut mods = 0;
    let mut key = None;
    for part in text.split('+').map(|p| p.trim().to_ascii_lowercase()) {
        match part.as_str() {
            "ctrl" | "control" => mods |= MOD_CONTROL,
            "alt" | "option" => mods |= MOD_ALT,
            "shift" => mods |= MOD_SHIFT,
            "win" | "windows" | "super" | "cmd" => mods |= MOD_WIN,
            other => {
                if key.is_some() {
                    return None;
                }
                key = Some(virtual_key(other)?);
            }
        }
    }
    (mods != 0).then_some(())?;
    Some((mods, key?))
}

fn virtual_key(name: &str) -> Option<u32> {
    let mut chars = name.chars();
    let first = chars.next()?;
    if chars.next().is_none() {
        if first.is_ascii_alphabetic() {
            return Some(first.to_ascii_uppercase() as u32);
        }
        if first.is_ascii_digit() {
            return Some(first as u32);
        }
    }
    if let Some(n) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        if (1..=24).contains(&n) {
            return Some(0x6F + n);
        }
    }
    Some(match name {
        "space" => 0x20,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "end" => 0x23,
        "home" => 0x24,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        "tab" => 0x09,
        "enter" | "return" => 0x0D,
        "escape" | "esc" => 0x1B,
        "backspace" => 0x08,
        "grave" | "`" | "backtick" => 0xC0,
        "slash" | "/" => 0xBF,
        "backslash" | "\\" => 0xDC,
        "comma" | "," => 0xBC,
        "period" | "." => 0xBE,
        "semicolon" | ";" => 0xBA,
        "minus" | "-" => 0xBD,
        "equals" | "=" => 0xBB,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn common_combinations_parse() {
        assert_eq!(parse_hotkey("ctrl+space"), Some((MOD_CONTROL, 0x20)));
        assert_eq!(parse_hotkey("Alt + Space"), Some((MOD_ALT, 0x20)));
        assert_eq!(
            parse_hotkey("win+shift+s"),
            Some((MOD_WIN | MOD_SHIFT, 'S' as u32))
        );
        assert_eq!(parse_hotkey("ctrl+f12"), Some((MOD_CONTROL, 0x7B)));
        assert_eq!(parse_hotkey("cmd+1"), Some((MOD_WIN, '1' as u32)));
    }

    #[test]
    fn nonsense_is_refused() {
        assert_eq!(parse_hotkey("space"), None, "a bare key would break typing");
        assert_eq!(parse_hotkey("ctrl+"), None);
        assert_eq!(parse_hotkey("ctrl+a+b"), None);
        assert_eq!(parse_hotkey("ctrl+banana"), None);
        assert_eq!(parse_hotkey(""), None);
        assert_eq!(parse_hotkey("ctrl+f25"), None);
    }
}
