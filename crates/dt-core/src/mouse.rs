//! Mouse reporting.

use crate::input::Mods;

/// Mouse button or wheel direction.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MouseButton {
    Left,
    Middle,
    Right,
    WheelUp,
    WheelDown,
    None,
}

/// What happened.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MouseAction {
    Press,
    Release,
    Motion,
}

/// A mouse event in zero-based cells.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MouseInput {
    pub button: MouseButton,
    pub action: MouseAction,
    pub col: u16,
    pub row: u16,
    pub mods: Mods,
}

/// Which events the application asked for.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MouseLevel {
    #[default]
    Off,
    Press,
    Drag,
    Any,
}

/// Mouse reporting state.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MouseModes {
    pub level: MouseLevel,
    pub sgr: bool,
}

/// Encodes a mouse event, or returns `None` if the application did not ask for it.
#[must_use]
#[allow(
    clippy::cast_possible_truncation,
    reason = "legacy values are range-checked to fit in a byte"
)]
pub fn encode_mouse(input: &MouseInput, modes: &MouseModes) -> Option<Vec<u8>> {
    let wanted = match (modes.level, input.action) {
        (MouseLevel::Off, _) | (MouseLevel::Press, MouseAction::Motion) => false,
        (_, MouseAction::Press | MouseAction::Release) | (MouseLevel::Any, MouseAction::Motion) => {
            true
        }
        (MouseLevel::Drag, MouseAction::Motion) => input.button != MouseButton::None,
    };
    if !wanted {
        return None;
    }
    let base: u16 = match input.button {
        MouseButton::Left => 0,
        MouseButton::Middle => 1,
        MouseButton::Right => 2,
        MouseButton::None => 3,
        MouseButton::WheelUp => 64,
        MouseButton::WheelDown => 65,
    };
    let modifiers = u16::from(input.mods.shift) * 4
        + u16::from(input.mods.alt) * 8
        + u16::from(input.mods.ctrl) * 16;
    let motion = if input.action == MouseAction::Motion {
        32
    } else {
        0
    };
    let code = base + modifiers + motion;
    let (col, row) = (u32::from(input.col) + 1, u32::from(input.row) + 1);
    if modes.sgr {
        let suffix = if input.action == MouseAction::Release {
            'm'
        } else {
            'M'
        };
        return Some(format!("\x1b[<{code};{col};{row}{suffix}").into_bytes());
    }
    if col > 223 || row > 223 {
        return None;
    }
    let legacy = if input.action == MouseAction::Release {
        3 + modifiers
    } else {
        code
    };
    Some(vec![
        0x1b,
        b'[',
        b'M',
        32 + legacy as u8,
        32 + col as u8,
        32 + row as u8,
    ])
}
