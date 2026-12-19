// SPDX-License-Identifier: GPL-3.0-or-later
//! Keys in the terms the web engine wants: X keysyms and XKB key codes.
//!
//! GUI toolkits name keys the way the web does (`"ArrowLeft"`, `"KeyA"`),
//! so that is what this translates from. iced's and winit's enums print
//! these very names with `{:?}`.

use crate::Modifiers;

/// A key going down or up.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Key {
    pub pressed: bool,
    /// What the key means, as an X keysym.
    pub keysym: u32,
    /// Which key it is, as an XKB key code (the kernel's code plus 8), or 0
    /// if unknown. Pages see it as `KeyboardEvent.code`.
    pub code: u32,
    pub modifiers: Modifiers,
}

impl Key {
    /// From the web's names: `key` is the character the key types with the
    /// current modifiers, or a name such as `Enter`; `code` is the physical
    /// key, such as `KeyA`. `None` for keys a page has no use for.
    pub fn from_names(pressed: bool, key: &str, code: &str, modifiers: Modifiers) -> Option<Key> {
        let mut characters = key.chars();
        let keysym = match (characters.next(), characters.next()) {
            (Some(character), None) => keysym_for_char(character)?,
            _ => keysym_for_name(key, code)?,
        };
        Some(Key { pressed, keysym, code: code_for_name(code), modifiers })
    }
}

/// The keysym that types `character`.
pub fn keysym_for_char(character: char) -> Option<u32> {
    match u32::from(character) {
        code @ (0x20..=0x7e | 0xa0..=0xff) => Some(code),
        0x00..=0x1f | 0x7f..=0x9f => None,
        // The range X reserves for the rest of Unicode.
        code => Some(0x0100_0000 | code),
    }
}

fn keysym_for_name(key: &str, code: &str) -> Option<u32> {
    let right = code.ends_with("Right");
    let keypad = code.starts_with("Numpad");
    Some(match key {
        "Backspace" => 0xff08,
        "Tab" => 0xff09,
        "Enter" if keypad => 0xff8d,
        "Enter" => 0xff0d,
        "Escape" => 0xff1b,
        "Space" => 0x20,
        "Delete" => 0xffff,
        "Insert" => 0xff63,
        "Home" => 0xff50,
        "ArrowLeft" => 0xff51,
        "ArrowUp" => 0xff52,
        "ArrowRight" => 0xff53,
        "ArrowDown" => 0xff54,
        "PageUp" => 0xff55,
        "PageDown" => 0xff56,
        "End" => 0xff57,
        "Shift" if right => 0xffe2,
        "Shift" => 0xffe1,
        "Control" if right => 0xffe4,
        "Control" => 0xffe3,
        "CapsLock" => 0xffe5,
        "Alt" if right => 0xffea,
        "Alt" => 0xffe9,
        "AltGraph" => 0xfe03,
        "Super" | "Meta" if right => 0xffec,
        "Super" | "Meta" => 0xffeb,
        "ContextMenu" => 0xff67,
        _ => {
            let number: u32 = key.strip_prefix('F')?.parse().ok()?;
            if !(1..=12).contains(&number) {
                return None;
            }
            0xffbd + number
        }
    })
}

/// The kernel's codes for the keys of a PC keyboard, in their order there.
fn code_for_name(name: &str) -> u32 {
    const ROWS: &[(u32, &[&str])] = &[
        (1, &["Escape", "Digit1", "Digit2", "Digit3", "Digit4", "Digit5", "Digit6", "Digit7"]),
        (9, &["Digit8", "Digit9", "Digit0", "Minus", "Equal", "Backspace", "Tab"]),
        (16, &["KeyQ", "KeyW", "KeyE", "KeyR", "KeyT", "KeyY", "KeyU", "KeyI", "KeyO", "KeyP"]),
        (26, &["BracketLeft", "BracketRight", "Enter", "ControlLeft"]),
        (30, &["KeyA", "KeyS", "KeyD", "KeyF", "KeyG", "KeyH", "KeyJ", "KeyK", "KeyL"]),
        (39, &["Semicolon", "Quote", "Backquote", "ShiftLeft", "Backslash"]),
        (44, &["KeyZ", "KeyX", "KeyC", "KeyV", "KeyB", "KeyN", "KeyM", "Comma", "Period"]),
        (53, &["Slash", "ShiftRight", "NumpadMultiply", "AltLeft", "Space", "CapsLock"]),
        (59, &["F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "NumLock"]),
        (70, &["ScrollLock", "Numpad7", "Numpad8", "Numpad9", "NumpadSubtract", "Numpad4"]),
        (76, &["Numpad5", "Numpad6", "NumpadAdd", "Numpad1", "Numpad2", "Numpad3", "Numpad0"]),
        (83, &["NumpadDecimal"]),
        (86, &["IntlBackslash", "F11", "F12"]),
        (96, &["NumpadEnter", "ControlRight", "NumpadDivide", "PrintScreen", "AltRight"]),
        (102, &["Home", "ArrowUp", "PageUp", "ArrowLeft", "ArrowRight", "End", "ArrowDown"]),
        (109, &["PageDown", "Insert", "Delete"]),
        (125, &["MetaLeft", "MetaRight", "ContextMenu"]),
    ];
    let name = match name {
        "SuperLeft" => "MetaLeft",
        "SuperRight" => "MetaRight",
        name => name,
    };
    ROWS.iter()
        .find_map(|(first, names)| {
            names.iter().position(|&n| n == name).map(|index| first + index as u32 + 8)
        })
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key(key: &str, code: &str) -> Option<(u32, u32)> {
        Key::from_names(true, key, code, Modifiers::default()).map(|key| (key.keysym, key.code))
    }

    #[test]
    fn characters() {
        assert_eq!(key("a", "KeyA"), Some((0x61, 38)));
        assert_eq!(key("A", "KeyA"), Some((0x41, 38)));
        assert_eq!(key("é", "Digit2"), Some((0xe9, 11)));
        assert_eq!(key("€", "KeyE"), Some((0x0100_20ac, 26)));
        assert_eq!(key("ж", "Semicolon"), Some((0x0100_0436, 47)));
        assert_eq!(key("\u{8}", "Backspace"), None);
        assert_eq!(key(" ", "Space"), Some((0x20, 65)));
    }

    #[test]
    fn named_keys() {
        assert_eq!(key("Enter", "Enter"), Some((0xff0d, 36)));
        assert_eq!(key("Enter", "NumpadEnter"), Some((0xff8d, 104)));
        assert_eq!(key("ArrowDown", "ArrowDown"), Some((0xff54, 116)));
        assert_eq!(key("PageDown", "PageDown"), Some((0xff56, 117)));
        assert_eq!(key("Delete", "Delete"), Some((0xffff, 119)));
        assert_eq!(key("Shift", "ShiftRight"), Some((0xffe2, 62)));
        assert_eq!(key("Control", "ControlLeft"), Some((0xffe3, 37)));
        assert_eq!(key("F1", "F1"), Some((0xffbe, 67)));
        assert_eq!(key("F12", "F12"), Some((0xffc9, 96)));
        assert_eq!(key("Super", "SuperLeft"), Some((0xffeb, 133)));
        assert_eq!(key("AudioVolumeUp", "AudioVolumeUp"), None);
        assert_eq!(key("Fancy", ""), None);
        assert_eq!(key("", ""), None);
        // An unknown place on the keyboard still types.
        assert_eq!(key("x", "Unheard"), Some((0x78, 0)));
    }
}
