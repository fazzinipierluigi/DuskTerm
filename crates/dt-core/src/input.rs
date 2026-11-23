//! Keyboard encoding.

/// Logical keys the terminal understands.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Key {
    Char(char),
    Enter,
    Tab,
    Backspace,
    Escape,
    Up,
    Down,
    Left,
    Right,
    Home,
    End,
    PageUp,
    PageDown,
    Insert,
    Delete,
    F(u8),
}

/// Active modifiers.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Mods {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
}

impl Mods {
    /// xterm modifier parameter, or `None` without modifiers.
    #[must_use]
    pub const fn parameter(self) -> Option<u8> {
        let value = 1 + self.shift as u8 + 2 * self.alt as u8 + 4 * self.ctrl as u8;
        if value == 1 { None } else { Some(value) }
    }
}

/// A key press.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KeyInput {
    pub key: Key,
    pub mods: Mods,
}

/// Terminal modes that change key encoding.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct InputModes {
    pub application_cursor: bool,
    pub newline: bool,
}

fn cursor_key(final_byte: u8, held: Mods, application: bool) -> Vec<u8> {
    match held.parameter() {
        Some(parameter) => format!("\x1b[1;{parameter}{}", char::from(final_byte)).into_bytes(),
        None if application => vec![0x1b, b'O', final_byte],
        None => vec![0x1b, b'[', final_byte],
    }
}

fn tilde_key(code: u8, mods: Mods) -> Vec<u8> {
    match mods.parameter() {
        Some(parameter) => format!("\x1b[{code};{parameter}~").into_bytes(),
        None => format!("\x1b[{code}~").into_bytes(),
    }
}

fn function_key(number: u8, mods: Mods) -> Option<Vec<u8>> {
    const CODES: [u8; 8] = [15, 17, 18, 19, 20, 21, 23, 24];
    match number {
        1..=4 => {
            let final_byte = b'P' + number - 1;
            Some(match mods.parameter() {
                Some(parameter) => {
                    format!("\x1b[1;{parameter}{}", char::from(final_byte)).into_bytes()
                }
                None => vec![0x1b, b'O', final_byte],
            })
        }
        5..=12 => Some(tilde_key(CODES[usize::from(number - 5)], mods)),
        _ => None,
    }
}

const fn control_byte(ch: char) -> Option<u8> {
    match ch {
        'a'..='z' => Some(ch as u8 - b'a' + 1),
        'A'..='Z' => Some(ch as u8 - b'A' + 1),
        ' ' | '@' | '2' => Some(0),
        '[' | '3' => Some(0x1b),
        '\\' | '4' => Some(0x1c),
        ']' | '5' => Some(0x1d),
        '^' | '6' => Some(0x1e),
        '_' | '-' | '7' => Some(0x1f),
        '?' | '8' => Some(0x7f),
        _ => None,
    }
}

fn with_alt(mut bytes: Vec<u8>, alt: bool) -> Vec<u8> {
    if alt {
        bytes.insert(0, 0x1b);
    }
    bytes
}

fn char_key(ch: char, mods: Mods) -> Vec<u8> {
    if mods.ctrl
        && let Some(byte) = control_byte(ch)
    {
        return with_alt(vec![byte], mods.alt);
    }
    let mut buffer = [0; 4];
    with_alt(ch.encode_utf8(&mut buffer).as_bytes().to_vec(), mods.alt)
}

/// Encodes a key press for the child process.
#[must_use]
pub fn encode_key(input: &KeyInput, modes: &InputModes) -> Option<Vec<u8>> {
    let held = input.mods;
    let application = modes.application_cursor;
    Some(match input.key {
        Key::Char(ch) => char_key(ch, held),
        Key::Enter => with_alt(
            if modes.newline {
                b"\r\n".to_vec()
            } else {
                b"\r".to_vec()
            },
            held.alt,
        ),
        Key::Tab if held.shift => b"\x1b[Z".to_vec(),
        Key::Tab => with_alt(b"\t".to_vec(), held.alt),
        Key::Backspace => with_alt(vec![if held.ctrl { 0x08 } else { 0x7f }], held.alt),
        Key::Escape => with_alt(vec![0x1b], held.alt),
        Key::Up => cursor_key(b'A', held, application),
        Key::Down => cursor_key(b'B', held, application),
        Key::Right => cursor_key(b'C', held, application),
        Key::Left => cursor_key(b'D', held, application),
        Key::Home => cursor_key(b'H', held, application),
        Key::End => cursor_key(b'F', held, application),
        Key::Insert => tilde_key(2, held),
        Key::Delete => tilde_key(3, held),
        Key::PageUp => tilde_key(5, held),
        Key::PageDown => tilde_key(6, held),
        Key::F(number) => function_key(number, held)?,
    })
}
