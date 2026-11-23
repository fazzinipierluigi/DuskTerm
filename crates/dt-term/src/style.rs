//! Colors and text attributes.

/// Terminal default color.
pub const DEFAULT_COLOR: u32 = u32::MAX;
pub const BOLD: u16 = 1;
pub const DIM: u16 = 1 << 1;
pub const ITALIC: u16 = 1 << 2;
pub const UNDERLINE: u16 = 1 << 3;
pub const BLINK: u16 = 1 << 4;
pub const INVERSE: u16 = 1 << 5;
pub const HIDDEN: u16 = 1 << 6;
pub const STRIKE: u16 = 1 << 7;
pub(crate) const STYLE_MASK: u16 = 0xff;

const INDEXED_TAG: u32 = 0x0100_0000;

/// Encodes a palette color.
#[must_use]
pub const fn indexed(index: u8) -> u32 {
    INDEXED_TAG | index as u32
}

/// Encodes a 24-bit color.
#[must_use]
pub const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    ((red as u32) << 16) | ((green as u32) << 8) | blue as u32
}

/// Colors and attributes applied to printed cells.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub struct Style {
    pub fg: u32,
    pub bg: u32,
    pub flags: u16,
}

impl Default for Style {
    fn default() -> Self {
        Self {
            fg: DEFAULT_COLOR,
            bg: DEFAULT_COLOR,
            flags: 0,
        }
    }
}
