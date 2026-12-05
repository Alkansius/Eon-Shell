//! Lightweight pure-Rust Linux evdev scancode decoder for Wayland `wl_keyboard`
//! (avoids needing `libxkbcommon-dev` C headers at build time).

/// Decoded action for a pressed keyboard scancode.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KeyAction {
    Char(char),
    Backspace,
    Submit,
    Clear,
    None,
}

/// Decodes a Linux evdev keycode (`wl_keyboard::Event::Key` already matches evdev
/// keycodes on Wayland; do NOT subtract 8).
pub fn decode_evdev_key(keycode: u32, shift: bool) -> KeyAction {
    match keycode {
        1 => KeyAction::Clear,     // KEY_ESC
        14 => KeyAction::Backspace, // KEY_BACKSPACE
        28 | 96 => KeyAction::Submit, // KEY_ENTER / KEY_KPENTER
        57 => KeyAction::Char(' '),   // KEY_SPACE
        2 => KeyAction::Char(if shift { '!' } else { '1' }),
        3 => KeyAction::Char(if shift { '@' } else { '2' }),
        4 => KeyAction::Char(if shift { '#' } else { '3' }),
        5 => KeyAction::Char(if shift { '$' } else { '4' }),
        6 => KeyAction::Char(if shift { '%' } else { '5' }),
        7 => KeyAction::Char(if shift { '^' } else { '6' }),
        8 => KeyAction::Char(if shift { '&' } else { '7' }),
        9 => KeyAction::Char(if shift { '*' } else { '8' }),
        10 => KeyAction::Char(if shift { '(' } else { '9' }),
        11 => KeyAction::Char(if shift { ')' } else { '0' }),
        12 => KeyAction::Char(if shift { '_' } else { '-' }),
        13 => KeyAction::Char(if shift { '+' } else { '=' }),
        16 => KeyAction::Char(if shift { 'Q' } else { 'q' }),
        17 => KeyAction::Char(if shift { 'W' } else { 'w' }),
        18 => KeyAction::Char(if shift { 'E' } else { 'e' }),
        19 => KeyAction::Char(if shift { 'R' } else { 'r' }),
        20 => KeyAction::Char(if shift { 'T' } else { 't' }),
        21 => KeyAction::Char(if shift { 'Y' } else { 'y' }),
        22 => KeyAction::Char(if shift { 'U' } else { 'u' }),
        23 => KeyAction::Char(if shift { 'I' } else { 'i' }),
        24 => KeyAction::Char(if shift { 'O' } else { 'o' }),
        25 => KeyAction::Char(if shift { 'P' } else { 'p' }),
        26 => KeyAction::Char(if shift { '{' } else { '[' }),
        27 => KeyAction::Char(if shift { '}' } else { ']' }),
        30 => KeyAction::Char(if shift { 'A' } else { 'a' }),
        31 => KeyAction::Char(if shift { 'S' } else { 's' }),
        32 => KeyAction::Char(if shift { 'D' } else { 'd' }),
        33 => KeyAction::Char(if shift { 'F' } else { 'f' }),
        34 => KeyAction::Char(if shift { 'G' } else { 'g' }),
        35 => KeyAction::Char(if shift { 'H' } else { 'h' }),
        36 => KeyAction::Char(if shift { 'J' } else { 'j' }),
        37 => KeyAction::Char(if shift { 'K' } else { 'k' }),
        38 => KeyAction::Char(if shift { 'L' } else { 'l' }),
        39 => KeyAction::Char(if shift { ':' } else { ';' }),
        40 => KeyAction::Char(if shift { '"' } else { '\'' }),
        41 => KeyAction::Char(if shift { '~' } else { '`' }),
        43 => KeyAction::Char(if shift { '|' } else { '\\' }),
        44 => KeyAction::Char(if shift { 'Z' } else { 'z' }),
        45 => KeyAction::Char(if shift { 'X' } else { 'x' }),
        46 => KeyAction::Char(if shift { 'C' } else { 'c' }),
        47 => KeyAction::Char(if shift { 'V' } else { 'v' }),
        48 => KeyAction::Char(if shift { 'B' } else { 'b' }),
        49 => KeyAction::Char(if shift { 'N' } else { 'n' }),
        50 => KeyAction::Char(if shift { 'M' } else { 'm' }),
        51 => KeyAction::Char(if shift { '<' } else { ',' }),
        52 => KeyAction::Char(if shift { '>' } else { '.' }),
        53 => KeyAction::Char(if shift { '?' } else { '/' }),
        _ => KeyAction::None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn decodes_letters_shift_digits_and_controls() {
        assert_eq!(decode_evdev_key(18, false), KeyAction::Char('e'));
        assert_eq!(decode_evdev_key(18, true), KeyAction::Char('E'));
        assert_eq!(decode_evdev_key(3, true), KeyAction::Char('@'));
        assert_eq!(decode_evdev_key(14, false), KeyAction::Backspace);
        assert_eq!(decode_evdev_key(28, false), KeyAction::Submit);
    }
}
