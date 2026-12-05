//! Linux evdev keycode translation for `argus_ui::Overlay` (both shortcut keys and printable
//! text input for the inline text annotation tool).

use argus_ui::Key;

// Modifier keycodes from <linux/input-event-codes.h>.
pub const KEY_LEFTSHIFT: u32 = 42;
pub const KEY_RIGHTSHIFT: u32 = 54;
pub const KEY_LEFTCTRL: u32 = 29;
pub const KEY_RIGHTCTRL: u32 = 97;
pub const KEY_LEFTALT: u32 = 56;
pub const KEY_RIGHTALT: u32 = 100;
pub const KEY_LEFTMETA: u32 = 125;
pub const KEY_RIGHTMETA: u32 = 126;
pub const KEY_CAPSLOCK: u32 = 58;

/// Translate a Linux evdev keycode into `argus_ui::Key` (uppercase letters/digits regardless of
/// Shift, matching Windows `VK_*` semantics).
pub fn evdev_to_key(code: u32) -> Key {
    match code {
        1 => Key::Escape,
        14 => Key::Backspace,
        15 => Key::Tab,
        28 | 96 => Key::Enter,
        111 => Key::Delete,
        103 => Key::Up,
        105 => Key::Left,
        106 => Key::Right,
        108 => Key::Down,
        // Number row (1..=0)
        2 => Key::Char('1'),
        3 => Key::Char('2'),
        4 => Key::Char('3'),
        5 => Key::Char('4'),
        6 => Key::Char('5'),
        7 => Key::Char('6'),
        8 => Key::Char('7'),
        9 => Key::Char('8'),
        10 => Key::Char('9'),
        11 => Key::Char('0'),
        // Letters (US QWERTY physical positions)
        16 => Key::Char('Q'),
        17 => Key::Char('W'),
        18 => Key::Char('E'),
        19 => Key::Char('R'),
        20 => Key::Char('T'),
        21 => Key::Char('Y'),
        22 => Key::Char('U'),
        23 => Key::Char('I'),
        24 => Key::Char('O'),
        25 => Key::Char('P'),
        30 => Key::Char('A'),
        31 => Key::Char('S'),
        32 => Key::Char('D'),
        33 => Key::Char('F'),
        34 => Key::Char('G'),
        35 => Key::Char('H'),
        36 => Key::Char('J'),
        37 => Key::Char('K'),
        38 => Key::Char('L'),
        44 => Key::Char('Z'),
        45 => Key::Char('X'),
        46 => Key::Char('C'),
        47 => Key::Char('V'),
        48 => Key::Char('B'),
        49 => Key::Char('N'),
        50 => Key::Char('M'),
        _ => Key::Other,
    }
}

/// Translate a Linux evdev keycode to a printable US-layout character for the inline Text tool.
pub fn evdev_to_char(code: u32, shift: bool, caps_lock: bool) -> Option<char> {
    let upper = shift ^ caps_lock;
    let letter = |lo: char, hi: char| Some(if upper { hi } else { lo });
    let pair = |lo: char, hi: char| Some(if shift { hi } else { lo });

    match code {
        // Number row
        2 => pair('1', '!'),
        3 => pair('2', '@'),
        4 => pair('3', '#'),
        5 => pair('4', '$'),
        6 => pair('5', '%'),
        7 => pair('6', '^'),
        8 => pair('7', '&'),
        9 => pair('8', '*'),
        10 => pair('9', '('),
        11 => pair('0', ')'),
        12 => pair('-', '_'),
        13 => pair('=', '+'),
        // Top row
        16 => letter('q', 'Q'),
        17 => letter('w', 'W'),
        18 => letter('e', 'E'),
        19 => letter('r', 'R'),
        20 => letter('t', 'T'),
        21 => letter('y', 'Y'),
        22 => letter('u', 'U'),
        23 => letter('i', 'I'),
        24 => letter('o', 'O'),
        25 => letter('p', 'P'),
        26 => pair('[', '{'),
        27 => pair(']', '}'),
        // Home row
        30 => letter('a', 'A'),
        31 => letter('s', 'S'),
        32 => letter('d', 'D'),
        33 => letter('f', 'F'),
        34 => letter('g', 'G'),
        35 => letter('h', 'H'),
        36 => letter('j', 'J'),
        37 => letter('k', 'K'),
        38 => letter('l', 'L'),
        39 => pair(';', ':'),
        40 => pair('\'', '"'),
        41 => pair('`', '~'),
        43 => pair('\\', '|'),
        // Bottom row
        44 => letter('z', 'Z'),
        45 => letter('x', 'X'),
        46 => letter('c', 'C'),
        47 => letter('v', 'V'),
        48 => letter('b', 'B'),
        49 => letter('n', 'N'),
        50 => letter('m', 'M'),
        51 => pair(',', '<'),
        52 => pair('.', '>'),
        53 => pair('/', '?'),
        57 => Some(' '),
        // Numpad
        55 => Some('*'),
        71 => Some('7'),
        72 => Some('8'),
        73 => Some('9'),
        74 => Some('-'),
        75 => Some('4'),
        76 => Some('5'),
        77 => Some('6'),
        78 => Some('+'),
        79 => Some('1'),
        80 => Some('2'),
        81 => Some('3'),
        82 => Some('0'),
        83 => Some('.'),
        98 => Some('/'),
        _ => None,
    }
}

/// Translate a Linux evdev keycode into the Windows virtual-key code space used by
/// `argus_core::Hotkey` and `argus_ui::HotkeyDialog`.
pub fn evdev_to_vk(code: u32) -> Option<u16> {
    let vk = match code {
        KEY_LEFTSHIFT | KEY_RIGHTSHIFT => 0x10,
        KEY_LEFTCTRL | KEY_RIGHTCTRL => 0x11,
        KEY_LEFTALT | KEY_RIGHTALT => 0x12,
        KEY_LEFTMETA | KEY_RIGHTMETA => 0x5B,
        1 => 0x1B,       // Escape
        15 => 0x09,      // Tab
        28 | 96 => 0x0D, // Enter
        57 => 0x20,      // Space
        99 => 0x2C,      // PrintScreen / SysRq
        102 => 0x24,     // Home
        103 => 0x26,     // Up
        104 => 0x21,     // PageUp
        107 => 0x23,     // End
        108 => 0x28,     // Down
        109 => 0x22,     // PageDown
        110 => 0x2D,     // Insert
        111 => 0x2E,     // Delete
        // Digits
        2 => b'1' as u16,
        3 => b'2' as u16,
        4 => b'3' as u16,
        5 => b'4' as u16,
        6 => b'5' as u16,
        7 => b'6' as u16,
        8 => b'7' as u16,
        9 => b'8' as u16,
        10 => b'9' as u16,
        11 => b'0' as u16,
        // Letters
        16 => b'Q' as u16,
        17 => b'W' as u16,
        18 => b'E' as u16,
        19 => b'R' as u16,
        20 => b'T' as u16,
        21 => b'Y' as u16,
        22 => b'U' as u16,
        23 => b'I' as u16,
        24 => b'O' as u16,
        25 => b'P' as u16,
        30 => b'A' as u16,
        31 => b'S' as u16,
        32 => b'D' as u16,
        33 => b'F' as u16,
        34 => b'G' as u16,
        35 => b'H' as u16,
        36 => b'J' as u16,
        37 => b'K' as u16,
        38 => b'L' as u16,
        44 => b'Z' as u16,
        45 => b'X' as u16,
        46 => b'C' as u16,
        47 => b'V' as u16,
        48 => b'B' as u16,
        49 => b'N' as u16,
        50 => b'M' as u16,
        // F1..F10
        59..=68 => 0x70 + (code - 59) as u16,
        // F11..F12
        87 => 0x7A,
        88 => 0x7B,
        // F13..F24
        183..=194 => 0x7C + (code - 183) as u16,
        _ => return None,
    };
    Some(vk)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_shortcuts_and_text() {
        assert_eq!(evdev_to_key(1), Key::Escape);
        assert_eq!(evdev_to_key(28), Key::Enter);
        assert_eq!(evdev_to_key(30), Key::Char('A'));
        assert_eq!(evdev_to_key(2), Key::Char('1'));
        assert_eq!(evdev_to_char(30, false, false), Some('a'));
        assert_eq!(evdev_to_char(30, true, false), Some('A'));
        assert_eq!(evdev_to_char(30, false, true), Some('A'));
        assert_eq!(evdev_to_char(30, true, true), Some('a'));
        assert_eq!(evdev_to_char(2, true, false), Some('!'));
        assert_eq!(evdev_to_char(57, false, false), Some(' '));
    }

    #[test]
    fn maps_evdev_to_vk() {
        assert_eq!(evdev_to_vk(31), Some(b'S' as u16));
        assert_eq!(evdev_to_vk(99), Some(0x2C)); // PrintScreen
        assert_eq!(evdev_to_vk(59), Some(0x70)); // F1
        assert_eq!(evdev_to_vk(88), Some(0x7B)); // F12
        assert_eq!(evdev_to_vk(194), Some(0x87)); // F24
        assert_eq!(evdev_to_vk(KEY_LEFTMETA), Some(0x5B));
        assert_eq!(evdev_to_vk(9999), None);
    }
}
