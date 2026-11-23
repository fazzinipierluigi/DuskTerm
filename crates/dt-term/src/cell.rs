//! Compact 16-byte grid cell.

use crate::style::{DEFAULT_COLOR, STYLE_MASK, Style};

pub(crate) const WIDE: u16 = 1 << 8;
pub(crate) const SPACER: u16 = 1 << 9;
pub(crate) const COMBINING: u16 = 1 << 10;

/// One grid cell. Combining marks live out of line in the row.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub fg: u32,
    pub bg: u32,
    pub(crate) flags: u16,
    pub(crate) link: u16,
}

impl Default for Cell {
    fn default() -> Self {
        Self {
            ch: ' ',
            fg: DEFAULT_COLOR,
            bg: DEFAULT_COLOR,
            flags: 0,
            link: 0,
        }
    }
}

impl Cell {
    pub(crate) fn styled(ch: char, style: Style, extra_flags: u16, link: u16) -> Self {
        Self {
            ch,
            fg: style.fg,
            bg: style.bg,
            flags: (style.flags & STYLE_MASK) | extra_flags,
            link,
        }
    }

    pub(crate) fn blank(bg: u32) -> Self {
        Self {
            bg,
            ..Self::default()
        }
    }

    /// Text attributes without layout flags.
    pub const fn style_flags(&self) -> u16 {
        self.flags & STYLE_MASK
    }

    pub const fn style(&self) -> Style {
        Style {
            fg: self.fg,
            bg: self.bg,
            flags: self.style_flags(),
        }
    }

    /// First half of a double-width character.
    pub const fn is_wide(&self) -> bool {
        self.flags & WIDE != 0
    }

    /// Second half of a double-width character.
    pub const fn is_spacer(&self) -> bool {
        self.flags & SPACER != 0
    }

    pub const fn has_combining(&self) -> bool {
        self.flags & COMBINING != 0
    }

    /// Hyperlink id, or zero.
    pub const fn link(&self) -> u16 {
        self.link
    }

    #[allow(dead_code, reason = "used by scrollback compaction")]
    pub(crate) fn is_blank(&self) -> bool {
        self.ch == ' '
            && self.flags == 0
            && self.fg == DEFAULT_COLOR
            && self.bg == DEFAULT_COLOR
            && self.link == 0
    }
}
