//! Maps GPUI keystrokes to terminal keys.

use dt_core::input::{Key, KeyInput, Mods};
use gpui::{Keystroke, Modifiers};

pub(crate) const fn mods(modifiers: Modifiers) -> Mods {
    Mods {
        ctrl: modifiers.control,
        alt: modifiers.alt,
        shift: modifiers.shift,
    }
}

fn named(key: &str) -> Option<Key> {
    Some(match key {
        "enter" => Key::Enter,
        "tab" => Key::Tab,
        "backspace" => Key::Backspace,
        "escape" => Key::Escape,
        "up" => Key::Up,
        "down" => Key::Down,
        "left" => Key::Left,
        "right" => Key::Right,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "insert" => Key::Insert,
        "delete" => Key::Delete,
        _ => {
            let number = key.strip_prefix('f')?.parse::<u8>().ok()?;
            Key::F(number)
        }
    })
}

/// Returns a key to encode, or `None` for plain text that the input handler receives.
pub(crate) fn to_key_input(keystroke: &Keystroke) -> Option<KeyInput> {
    let held = mods(keystroke.modifiers);
    if let Some(key) = named(&keystroke.key) {
        return Some(KeyInput { key, mods: held });
    }
    if !held.ctrl && !held.alt {
        return None;
    }
    let ch = if keystroke.key == "space" {
        ' '
    } else if held.ctrl {
        keystroke.key.chars().next()?
    } else {
        keystroke
            .key_char
            .as_deref()
            .unwrap_or(&keystroke.key)
            .chars()
            .next()?
    };
    Some(KeyInput {
        key: Key::Char(ch),
        mods: held,
    })
}
