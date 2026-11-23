//! Rows and the visible grid.

use crate::cell::{COMBINING, Cell};
use std::collections::VecDeque;

/// One terminal row.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub(crate) struct Row {
    pub cells: Vec<Cell>,
    pub extras: Vec<(u16, Box<str>)>,
    pub wrapped: bool,
    /// The last cell is padding because a wide character wrapped to the next row.
    pub wide_pad: bool,
}

impl Row {
    pub fn blank(cols: usize, bg: u32) -> Self {
        Self {
            cells: vec![Cell::blank(bg); cols],
            ..Self::default()
        }
    }

    pub fn reset(&mut self, bg: u32) {
        self.cells.fill(Cell::blank(bg));
        self.extras.clear();
        self.wrapped = false;
        self.wide_pad = false;
    }

    pub fn extra(&self, x: usize) -> Option<&str> {
        self.extras
            .iter()
            .find(|(at, _)| usize::from(*at) == x)
            .map(|(_, text)| &**text)
    }

    fn drop_extra(&mut self, x: usize) {
        self.extras.retain(|(at, _)| usize::from(*at) != x);
    }

    /// Writes a cell, discarding combining marks of the old one.
    pub fn put(&mut self, x: usize, cell: Cell) {
        if self.cells[x].has_combining() {
            self.drop_extra(x);
        }
        self.cells[x] = cell;
    }

    pub fn append_combining(&mut self, x: usize, mark: char) {
        const MAX_MARK_BYTES: usize = 32;
        if let Some((_, text)) = self.extras.iter_mut().find(|(at, _)| usize::from(*at) == x) {
            if text.len() + mark.len_utf8() <= MAX_MARK_BYTES {
                let mut joined = String::with_capacity(text.len() + mark.len_utf8());
                joined.push_str(text);
                joined.push(mark);
                *text = joined.into_boxed_str();
            }
        } else {
            self.extras
                .push((x as u16, mark.to_string().into_boxed_str()));
            self.cells[x].flags |= COMBINING;
        }
    }

    /// Clears `[from, to)`, also clearing the other half of any split wide character.
    pub fn clear_range(&mut self, from: usize, to: usize, bg: u32) {
        let to = to.min(self.cells.len());
        if from >= to {
            return;
        }
        if from > 0 && self.cells[from].is_spacer() {
            self.put(from - 1, Cell::blank(bg));
        }
        if to < self.cells.len() && self.cells[to].is_spacer() {
            self.put(to, Cell::blank(bg));
        }
        for x in from..to {
            self.put(x, Cell::blank(bg));
        }
        self.wide_pad = false;
    }

    /// Inserts `count` blanks at `x`, shifting the rest right.
    pub fn insert_blanks(&mut self, x: usize, count: usize, bg: u32) {
        let cols = self.cells.len();
        let count = count.min(cols - x);
        if x > 0 && self.cells[x].is_spacer() {
            self.put(x - 1, Cell::blank(bg));
            self.put(x, Cell::blank(bg));
        }
        self.cells
            .splice(x..x, std::iter::repeat_n(Cell::blank(bg), count));
        self.cells.truncate(cols);
        self.extras.retain_mut(|(at, _)| {
            if usize::from(*at) >= x {
                *at += count as u16;
            }
            usize::from(*at) < cols
        });
        if self.cells[cols - 1].is_wide() {
            self.put(cols - 1, Cell::blank(bg));
        }
        self.wide_pad = false;
    }

    /// Deletes `count` cells at `x`, shifting the rest left.
    pub fn delete_cells(&mut self, x: usize, count: usize, bg: u32) {
        let cols = self.cells.len();
        let count = count.min(cols - x);
        if x > 0 && self.cells[x].is_spacer() {
            self.put(x - 1, Cell::blank(bg));
        }
        if x + count < cols && self.cells[x + count].is_spacer() {
            self.put(x + count, Cell::blank(bg));
        }
        self.extras.retain_mut(|(at, _)| {
            let position = usize::from(*at);
            if position >= x + count {
                *at -= count as u16;
                true
            } else {
                position < x
            }
        });
        self.cells.drain(x..x + count);
        self.cells.resize(cols, Cell::blank(bg));
        self.wide_pad = false;
    }

    /// Appends the text of the first `end` cells.
    pub fn push_text(&self, end: usize, text: &mut String) {
        for (x, cell) in self.cells.iter().enumerate().take(end) {
            if cell.is_spacer() {
                continue;
            }
            text.push(cell.ch);
            if cell.has_combining()
                && let Some(extra) = self.extra(x)
            {
                text.push_str(extra);
            }
        }
    }

    /// Display text without trailing blanks.
    pub fn text(&self) -> String {
        let mut text = String::with_capacity(self.cells.len());
        self.push_text(self.cells.len(), &mut text);
        text.truncate(text.trim_end_matches(' ').len());
        text
    }

    /// Appends this row to a logical line, without wrap padding or trailing blanks.
    pub fn push_logical(&self, line: &mut String) {
        if self.wrapped {
            let end = self.cells.len().saturating_sub(usize::from(self.wide_pad));
            self.push_text(end, line);
        } else {
            line.push_str(&self.text());
        }
    }
}

/// Visible screen rows.
#[derive(Clone, Debug)]
pub(crate) struct Grid {
    pub rows: VecDeque<Row>,
    pub cols: usize,
}

impl Grid {
    pub fn new(cols: usize, rows: usize) -> Self {
        Self {
            rows: (0..rows)
                .map(|_| Row::blank(cols, crate::style::DEFAULT_COLOR))
                .collect(),
            cols,
        }
    }

    pub fn height(&self) -> usize {
        self.rows.len()
    }
}
