//! Cell, style and row types.

pub const DEFAULT_COLOR: u32 = u32::MAX;
pub const BOLD: u16 = 1;
pub const ITALIC: u16 = 2;
pub const UNDERLINE: u16 = 4;
pub const INVERSE: u16 = 8;

#[must_use]
pub const fn indexed(n: u8) -> u32 {
    0x0100_0000 | n as u32
}

#[must_use]
pub const fn rgb(r: u8, g: u8, b: u8) -> u32 {
    ((r as u32) << 16) | ((g as u32) << 8) | b as u32
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Style {
    pub fg: u32,
    pub bg: u32,
    pub flags: u16,
}

impl Default for Style {
    fn default() -> Self {
        Self { fg: DEFAULT_COLOR, bg: DEFAULT_COLOR, flags: 0 }
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Cell {
    pub ch: char,
    pub extra: Option<Box<str>>,
    pub style: Style,
    pub wide: bool,
    pub spacer: bool,
}

impl Default for Cell {
    fn default() -> Self {
        Self { ch: ' ', extra: None, style: Style::default(), wide: false, spacer: false }
    }
}

impl Cell {
    #[must_use]
    pub fn text(&self) -> String {
        if self.spacer {
            return String::new();
        }
        let mut text = String::from(self.ch);
        if let Some(extra) = &self.extra {
            text.push_str(extra);
        }
        text
    }

    pub(crate) fn is_blank(&self) -> bool {
        self.ch == ' ' && self.extra.is_none() && !self.wide && !self.spacer && self.style == Style::default()
    }
}

#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Row {
    pub cells: Vec<Cell>,
    pub wrapped: bool,
    /// The last cell is padding because a wide character wrapped to the next row.
    pub wide_pad: bool,
}

impl Row {
    pub(crate) fn blank(cols: usize) -> Self {
        Self { cells: vec![Cell::default(); cols], wrapped: false, wide_pad: false }
    }

    pub(crate) fn text(&self) -> String {
        let text: String = self.cells.iter().map(Cell::text).collect();
        text.trim_end_matches(' ').to_owned()
    }
}
