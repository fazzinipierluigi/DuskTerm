//! Public terminal API.

use crate::cell::Cell;
use crate::grid::Row;
use crate::integration::CommandBlock;
use crate::modes::{CursorShape, CursorState, Modes};
use crate::performer::State;
use crate::selection::{Point, Selection, SelectionKind, SelectionRange, is_word_char};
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
    CommandEnd {
        exit: Option<i32>,
    },
    Progress {
        state: u8,
        percent: u8,
    },
    /// A desktop notification asked for with OSC 9 (`ESC ] 9 ; text`, iTerm2's form; `title`
    /// is empty) or OSC 777 (`ESC ] 777 ; notify ; title ; body`, urxvt's form).
    Notify {
        title: String,
        body: String,
    },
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
    /// Characters that end a word for double-click selection, besides whitespace, as Tabby's
    /// `terminal.wordSeparator`. `None` uses the built-in set.
    word_separators: Option<String>,
}

impl Terminal {
    pub fn new(config: TerminalConfig) -> Self {
        Self {
            parser: Parser::new(),
            state: State::new(config),
            guard: OscGuard::default(),
            word_separators: None,
        }
    }

    /// Sets the characters that end a word for double-click selection.
    pub fn set_word_separators(&mut self, separators: &str) {
        self.word_separators = Some(separators.to_owned());
    }

    /// Processes bytes from the child process.
    #[hotpath::measure]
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
                OscGuard::Escape | OscGuard::OscEscape => {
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
            }
        }
        self.parser.advance(&mut self.state, &bytes[start..]);
    }

    /// Resizes the grid, reflowing the primary screen and scrollback.
    #[hotpath::measure]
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

    /// Calls `visit` with the cells and combining marks shown at a view row.
    pub fn with_display_row<R>(
        &self,
        y: u16,
        visit: impl for<'a> FnOnce(&'a [Cell], &dyn Fn(usize) -> Option<&'a str>) -> R,
    ) -> R {
        let row = self.display_source(y);
        let row: &Row = &row;
        visit(&row.cells, &|x| row.extra(x))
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

    /// Absolute point shown at a view cell.
    pub fn point_at(&self, x: u16, y: u16) -> Point {
        let top = self
            .state
            .history
            .total()
            .saturating_sub(self.state.scroll_offset as u64);
        Point {
            line: top + u64::from(y),
            col: x,
        }
    }

    fn row_at(&self, line: u64) -> Option<Cow<'_, Row>> {
        let history = &self.state.history;
        let total = history.total();
        if line >= total {
            let y = usize::try_from(line - total).ok()?;
            return self.state.grid.rows.get(y).map(Cow::Borrowed);
        }
        let first = total - history.len() as u64;
        let index = usize::try_from(line.checked_sub(first)?).ok()?;
        history.row(index).map(Cow::Owned)
    }

    fn expand_word(&self, point: Point) -> (Point, Point) {
        let mut start = point;
        let mut end = point;
        let is_word = |at: Point| {
            self.row_at(at.line)
                .and_then(|row| row.cells.get(usize::from(at.col)).copied())
                .is_some_and(|cell| {
                    cell.is_spacer()
                        || match &self.word_separators {
                            Some(separators) => {
                                !cell.ch.is_whitespace() && !separators.contains(cell.ch)
                            }
                            None => is_word_char(cell.ch),
                        }
                })
        };
        if !is_word(point) {
            return (start, end);
        }
        loop {
            let previous = if start.col > 0 {
                Point {
                    line: start.line,
                    col: start.col - 1,
                }
            } else if start.line > 0
                && let Some(row) = self.row_at(start.line - 1)
                && row.wrapped
            {
                let skip = 1 + usize::from(row.wide_pad);
                Point {
                    line: start.line - 1,
                    col: row.cells.len().saturating_sub(skip) as u16,
                }
            } else {
                break;
            };
            if !is_word(previous) {
                break;
            }
            start = previous;
        }
        while let Some(row) = self.row_at(end.line) {
            let last = row
                .cells
                .len()
                .saturating_sub(1 + usize::from(row.wide_pad)) as u16;
            let next = if end.col < last {
                Point {
                    line: end.line,
                    col: end.col + 1,
                }
            } else if row.wrapped {
                Point {
                    line: end.line + 1,
                    col: 0,
                }
            } else {
                break;
            };
            if !is_word(next) {
                break;
            }
            end = next;
        }
        (start, end)
    }

    fn expand_line(&self, point: Point) -> (Point, Point) {
        let mut first = point.line;
        while first > 0 && self.row_at(first - 1).is_some_and(|row| row.wrapped) {
            first -= 1;
        }
        let mut last = point.line;
        while self.row_at(last).is_some_and(|row| row.wrapped) && self.row_at(last + 1).is_some() {
            last += 1;
        }
        (
            Point {
                line: first,
                col: 0,
            },
            Point {
                line: last,
                col: u16::MAX,
            },
        )
    }

    /// Normalizes and expands a selection.
    pub fn selection_range(&self, selection: &Selection) -> Option<SelectionRange> {
        let (low, high) = if selection.anchor <= selection.head {
            (selection.anchor, selection.head)
        } else {
            (selection.head, selection.anchor)
        };
        let (start, end, block) = match selection.kind {
            SelectionKind::Cell => (low, high, false),
            SelectionKind::Word => (self.expand_word(low).0, self.expand_word(high).1, false),
            SelectionKind::Line => (self.expand_line(low).0, self.expand_line(high).1, false),
            SelectionKind::Block => (
                Point {
                    line: low.line,
                    col: low.col.min(high.col),
                },
                Point {
                    line: high.line,
                    col: low.col.max(high.col),
                },
                true,
            ),
        };
        Some(SelectionRange { start, end, block })
    }

    fn range_text(&self, range: SelectionRange) -> String {
        let mut text = String::new();
        for line in range.start.line..=range.end.line {
            let Some(row) = self.row_at(line) else {
                continue;
            };
            let len = row.cells.len();
            let mut from = if range.block || line == range.start.line {
                usize::from(range.start.col)
            } else {
                0
            };
            let mut to = if range.block || line == range.end.line {
                (usize::from(range.end.col) + 1).min(len)
            } else {
                len
            };
            if from < len && from > 0 && row.cells[from].is_spacer() {
                from -= 1;
            }
            if row.wide_pad && to == len {
                to = to.saturating_sub(1);
            }
            let start_of_line = text.len();
            for x in from..to {
                let cell = row.cells[x];
                if cell.is_spacer() {
                    continue;
                }
                text.push(cell.ch);
                if let Some(extra) = row.extra(x) {
                    text.push_str(extra);
                }
            }
            let joins_next =
                row.wrapped && !range.block && to >= len.saturating_sub(usize::from(row.wide_pad));
            if !joins_next {
                let trimmed = text[start_of_line..].trim_end_matches(' ').len();
                text.truncate(start_of_line + trimmed);
                if line != range.end.line {
                    text.push('\n');
                }
            }
        }
        text
    }

    /// Text covered by a selection.
    pub fn selection_text(&self, selection: &Selection) -> String {
        self.selection_range(selection)
            .map_or_else(String::new, |range| self.range_text(range))
    }

    /// Validated hyperlink at a point.
    pub fn hyperlink_at(&self, point: Point) -> Option<&str> {
        let id = self
            .row_at(point.line)?
            .cells
            .get(usize::from(point.col))?
            .link();
        let index = usize::from(id).checked_sub(1)?;
        self.state.links.get(index).map(|uri| &**uri)
    }

    fn marked_text(&self, start: Point, end: Point) -> String {
        if end <= start {
            return String::new();
        }
        let last = if end.col > 0 {
            Point {
                line: end.line,
                col: end.col - 1,
            }
        } else {
            Point {
                line: end.line - 1,
                col: u16::MAX,
            }
        };
        let text = self.range_text(SelectionRange {
            start,
            end: last,
            block: false,
        });
        text.trim_end_matches(['\n', ' ']).to_owned()
    }

    /// The last command completed through OSC 133.
    pub fn last_command_block(&self) -> Option<CommandBlock> {
        let marks = self.state.marks;
        let output_start = marks.output_start?;
        let output_end = marks.output_end?;
        let command = marks
            .command_start
            .map_or_else(String::new, |start| self.marked_text(start, output_start));
        Some(CommandBlock {
            command,
            output: self.marked_text(output_start, output_end),
            exit: marks.exit,
            duration: marks.duration,
        })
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

    /// The user's cursor style, shown until an application sets one with DECSCUSR.
    pub fn set_default_cursor(&mut self, shape: CursorShape, blinking: bool) {
        self.state.set_default_cursor(shape, blinking);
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
