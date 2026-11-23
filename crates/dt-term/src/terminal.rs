//! Public terminal API.

use crate::cell::Cell;
use crate::grid::Row;
use crate::modes::{CursorState, Modes};
use crate::performer::State;
use std::borrow::Cow;
use vte::Parser;

const MAX_OSC_BYTES: usize = 8 * 1024;

/// Terminal construction settings.
#[derive(Clone, Copy, Debug)]
pub struct TerminalConfig {
    pub cols: u16,
    pub rows: u16,
    pub scrollback: usize,
}

/// Something the application may react to.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum TermEvent {
    Title(String),
    Bell,
    Cwd(String),
    Prompt,
    CommandStart,
    CommandEnd { exit: Option<i32> },
    Progress { state: u8, percent: u8 },
}

/// Rows changed since the last call to [`Terminal::take_damage`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Damage {
    pub full: bool,
    pub rows: Vec<u16>,
}

/// Tracks OSC strings, because `vte` buffers them without a limit.
#[derive(Clone, Copy, Debug, Default)]
enum OscGuard {
    #[default]
    Ground,
    Escape,
    Osc(usize),
    OscEscape,
}

/// A terminal emulator without UI.
pub struct Terminal {
    parser: Parser,
    state: State,
    guard: OscGuard,
}

impl Terminal {
    pub fn new(config: TerminalConfig) -> Self {
        Self {
            parser: Parser::new(),
            state: State::new(config),
            guard: OscGuard::default(),
        }
    }

    /// Processes bytes from the child process.
    pub fn feed(&mut self, bytes: &[u8]) {
        let mut start = 0;
        let mut index = 0;
        while index < bytes.len() {
            match self.guard {
                OscGuard::Ground => match bytes[index..].iter().position(|&byte| byte == 0x1b) {
                    Some(offset) => {
                        index += offset + 1;
                        self.guard = OscGuard::Escape;
                    }
                    None => index = bytes.len(),
                },
                OscGuard::Escape => {
                    self.guard = match bytes[index] {
                        b']' => OscGuard::Osc(0),
                        0x1b => OscGuard::Escape,
                        _ => OscGuard::Ground,
                    };
                    index += 1;
                }
                OscGuard::Osc(length) => match bytes[index] {
                    0x07 | 0x18 | 0x1a => {
                        self.guard = OscGuard::Ground;
                        index += 1;
                    }
                    0x1b => {
                        self.guard = OscGuard::OscEscape;
                        index += 1;
                    }
                    _ if length >= MAX_OSC_BYTES => {
                        self.parser.advance(&mut self.state, &bytes[start..index]);
                        let skipped = bytes[index..]
                            .iter()
                            .position(|&byte| matches!(byte, 0x07 | 0x18 | 0x1a | 0x1b))
                            .unwrap_or(bytes.len() - index);
                        index += skipped;
                        start = index;
                    }
                    _ => {
                        self.guard = OscGuard::Osc(length + 1);
                        index += 1;
                    }
                },
                OscGuard::OscEscape => {
                    self.guard = if bytes[index] == b']' {
                        OscGuard::Osc(0)
                    } else {
                        OscGuard::Ground
                    };
                    index += 1;
                }
            }
        }
        self.parser.advance(&mut self.state, &bytes[start..]);
    }

    /// Resizes the grid, reflowing the primary screen and scrollback.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.state.resize(cols, rows);
    }

    pub const fn history_len(&self) -> usize {
        self.state.history.len()
    }

    /// Rows the view is scrolled above the live screen.
    pub const fn scroll_offset(&self) -> usize {
        self.state.scroll_offset
    }

    /// Scrolls the view. Positive values move up into history.
    pub fn scroll_by(&mut self, delta: isize) {
        if self.state.alt_active {
            return;
        }
        let limit = self.state.history.len();
        let current = self.state.scroll_offset.min(isize::MAX as usize) as isize;
        self.state.scroll_offset = current
            .saturating_add(delta)
            .clamp(0, limit.min(isize::MAX as usize) as isize)
            as usize;
        self.state.mark_all();
        if self.state.scroll_offset == 0 {
            self.state.history.release_cache();
        }
    }

    pub fn scroll_to_bottom(&mut self) {
        if self.state.scroll_offset != 0 {
            self.state.scroll_offset = 0;
            self.state.mark_all();
            self.state.history.release_cache();
        }
    }

    fn display_source(&self, y: u16) -> Cow<'_, Row> {
        let offset = self.state.scroll_offset;
        let y = usize::from(y);
        if offset > y {
            let line = self.state.history.len() - offset + y;
            let mut row = self.state.history.row(line).unwrap_or_default();
            row.cells.resize(self.state.grid.cols, Cell::default());
            Cow::Owned(row)
        } else {
            Cow::Borrowed(&self.state.grid.rows[y - offset])
        }
    }

    /// Cells shown at a view row, taking the scroll offset into account.
    pub fn display_row(&self, y: u16) -> Cow<'_, [Cell]> {
        match self.display_source(y) {
            Cow::Borrowed(row) => Cow::Borrowed(row.cells.as_slice()),
            Cow::Owned(row) => Cow::Owned(row.cells),
        }
    }

    /// Text shown at a view row, without trailing blanks.
    pub fn display_text(&self, y: u16) -> String {
        self.display_source(y).text()
    }

    /// Unwrapped lines of history and screen, without trailing empty lines.
    pub fn logical_lines(&self) -> Vec<String> {
        let mut lines = Vec::new();
        let mut current = String::new();
        let mut visit = |row: &Row| {
            row.push_logical(&mut current);
            if !row.wrapped {
                lines.push(std::mem::take(&mut current));
            }
        };
        self.state.history.for_each(&mut visit);
        for row in &self.state.grid.rows {
            visit(row);
        }
        if !current.is_empty() {
            lines.push(current);
        }
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    }

    /// Bytes the terminal must send back to the child.
    pub fn take_replies(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.state.replies)
    }

    pub fn take_events(&mut self) -> Vec<TermEvent> {
        std::mem::take(&mut self.state.events)
    }

    pub fn take_damage(&mut self) -> Damage {
        self.state.take_damage()
    }

    /// Grid size as `(cols, rows)`.
    pub fn size(&self) -> (u16, u16) {
        (self.state.grid.cols as u16, self.state.grid.height() as u16)
    }

    pub fn cursor(&self) -> CursorState {
        self.state.cursor_state()
    }

    pub const fn modes(&self) -> Modes {
        self.state.modes
    }

    pub const fn is_alt_screen(&self) -> bool {
        self.state.alt_active
    }

    /// Cells of a visible row.
    pub fn row(&self, y: u16) -> &[Cell] {
        &self.state.grid.rows[usize::from(y)].cells
    }

    pub fn row_wrapped(&self, y: u16) -> bool {
        self.state.grid.rows[usize::from(y)].wrapped
    }

    /// Row text without trailing blanks.
    pub fn line_text(&self, y: u16) -> String {
        self.state.grid.rows[usize::from(y)].text()
    }

    /// Text of one cell, including combining marks.
    pub fn cell_text(&self, x: u16, y: u16) -> String {
        let row = &self.state.grid.rows[usize::from(y)];
        let x = usize::from(x);
        let cell = row.cells[x];
        if cell.is_spacer() {
            return String::new();
        }
        let mut text = String::from(cell.ch);
        if let Some(extra) = row.extra(x) {
            text.push_str(extra);
        }
        text
    }

    /// Combining marks stored for a visible cell.
    pub fn combining(&self, x: u16, y: u16) -> Option<&str> {
        self.state.grid.rows[usize::from(y)].extra(usize::from(x))
    }

    /// Upper bound of OSC bytes the parser can currently hold.
    pub const fn osc_buffered_bytes(&self) -> usize {
        match self.guard {
            OscGuard::Osc(length) => {
                if length < MAX_OSC_BYTES {
                    length
                } else {
                    MAX_OSC_BYTES
                }
            }
            OscGuard::OscEscape => MAX_OSC_BYTES,
            _ => 0,
        }
    }
}
