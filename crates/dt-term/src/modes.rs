//! Terminal modes and cursor state.

/// Mouse reporting level.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum MouseMode {
    #[default]
    Off,
    Press,
    Drag,
    Any,
}

/// DEC and ANSI modes that affect input and output.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Modes {
    pub application_cursor: bool,
    pub application_keypad: bool,
    pub autowrap: bool,
    pub origin: bool,
    pub insert: bool,
    pub newline: bool,
    pub reverse_video: bool,
    pub bracketed_paste: bool,
    pub focus_reporting: bool,
    pub mouse: MouseMode,
    pub mouse_sgr: bool,
}

impl Default for Modes {
    fn default() -> Self {
        Self {
            application_cursor: false,
            application_keypad: false,
            autowrap: true,
            origin: false,
            insert: false,
            newline: false,
            reverse_video: false,
            bracketed_paste: false,
            focus_reporting: false,
            mouse: MouseMode::Off,
            mouse_sgr: false,
        }
    }
}

/// Cursor shape.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum CursorShape {
    #[default]
    Block,
    Underline,
    Bar,
}

/// Cursor position and appearance.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CursorState {
    pub x: u16,
    pub y: u16,
    pub visible: bool,
    pub shape: CursorShape,
    pub blinking: bool,
}
