//! Streaming reflow of scrollback and the primary screen.

use crate::cell::Cell;
use crate::grid::Row;
use crate::history::History;
use std::collections::VecDeque;

/// Cursor tracked through a reflow.
#[derive(Clone, Copy, Debug)]
pub(crate) struct TrackedCursor {
    pub x: usize,
    pub y: usize,
    pub pending_wrap: bool,
}

pub(crate) struct Reflowed {
    pub rows: VecDeque<Row>,
    pub history: History,
    pub cursor: TrackedCursor,
}

struct Rewrap {
    cols: usize,
    height: usize,
    current: Row,
    in_screen: bool,
    open: bool,
    history: History,
    tail: VecDeque<Row>,
    emitted: usize,
    evicted: usize,
    cursor: Option<(usize, usize, bool)>,
}

impl Rewrap {
    fn emit(&mut self, wrapped: bool) {
        let mut row = std::mem::take(&mut self.current);
        row.wrapped = wrapped;
        self.open = false;
        if self.in_screen {
            self.tail.push_back(row);
            self.emitted += 1;
            while self.tail.len() > self.height {
                // Never evict the cursor row. Rows that no longer fit below it are dropped.
                if self.cursor.is_some_and(|(row, _, _)| row == self.evicted) {
                    self.tail.pop_back();
                    if let Some(last) = self.tail.back_mut() {
                        last.wrapped = false;
                    }
                    break;
                }
                if let Some(oldest) = self.tail.pop_front() {
                    self.history.push(&oldest);
                    self.evicted += 1;
                }
            }
        } else {
            self.history.push(&row);
        }
    }

    fn record_cursor(&mut self) {
        let length = self.current.cells.len();
        self.cursor = Some(if length >= self.cols {
            (self.emitted, self.cols - 1, true)
        } else {
            (self.emitted, length, false)
        });
    }

    fn push_source(&mut self, row: &Row, cursor_x: Option<usize>) {
        let mut end = row.cells.len();
        if row.wide_pad {
            end = end.saturating_sub(1);
        }
        if !row.wrapped {
            while end > 0 && row.cells[end - 1].is_blank() {
                end -= 1;
            }
        }
        if let Some(x) = cursor_x {
            end = end.max(x.min(row.cells.len()));
        }
        let mut index = 0;
        while index < end {
            let mut cell = row.cells[index];
            if cell.is_spacer() {
                index += 1;
                continue;
            }
            let mut width = if cell.is_wide() && index + 1 < row.cells.len() {
                2
            } else {
                1
            };
            let source_width = width;
            let mut extra = row.extra(index);
            if width > self.cols {
                cell = Cell::blank(cell.bg);
                width = 1;
                extra = None;
            }
            if self.current.cells.len() + width > self.cols {
                if width == 2 && self.current.cells.len() + 1 == self.cols {
                    self.current.cells.push(Cell::default());
                    self.current.wide_pad = true;
                }
                self.emit(true);
            }
            if cursor_x.is_some_and(|x| (index..index + source_width).contains(&x)) {
                self.record_cursor();
            }
            let at = self.current.cells.len();
            self.current.cells.push(cell);
            if let Some(extra) = extra {
                self.current.extras.push((at as u16, extra.into()));
            }
            if width == 2 {
                self.current.cells.push(row.cells[index + 1]);
            }
            self.open = true;
            index += source_width;
        }
        if cursor_x.is_some_and(|x| x >= end) {
            self.record_cursor();
        }
        if row.wrapped {
            self.open = true;
        } else {
            self.emit(false);
        }
    }
}

/// Rewraps history and screen to `cols`, holding only one decoded block at a time.
pub(crate) fn reflow(
    history: History,
    screen: &VecDeque<Row>,
    cursor: TrackedCursor,
    cols: usize,
    height: usize,
) -> Reflowed {
    let limit = history.limit();
    let mut wrap = Rewrap {
        cols,
        height,
        current: Row::default(),
        in_screen: false,
        open: false,
        history: History::new(limit),
        tail: VecDeque::with_capacity(height + 1),
        emitted: 0,
        evicted: 0,
        cursor: None,
    };
    history.drain(|row| wrap.push_source(row, None));
    wrap.in_screen = true;

    let last_content = screen
        .iter()
        .rposition(|row| row.wrapped || row.cells.iter().any(|cell| !cell.is_blank()))
        .unwrap_or(0);
    let last = last_content
        .max(cursor.y)
        .min(screen.len().saturating_sub(1));
    for (y, row) in screen.iter().enumerate().take(last + 1) {
        let cursor_x = (y == cursor.y).then_some(cursor.x + usize::from(cursor.pending_wrap));
        wrap.push_source(row, cursor_x);
    }
    if wrap.open {
        wrap.emit(false);
    }

    let (out_row, x, pending_wrap) =
        wrap.cursor
            .unwrap_or((wrap.emitted.saturating_sub(1), 0, false));
    let y = out_row.saturating_sub(wrap.evicted).min(height - 1);
    let mut rows = wrap.tail;
    for row in &mut rows {
        row.cells.resize(cols, Cell::default());
    }
    while rows.len() < height {
        rows.push_back(Row::blank(cols, crate::style::DEFAULT_COLOR));
    }
    Reflowed {
        rows,
        history: wrap.history,
        cursor: TrackedCursor {
            x: x.min(cols - 1),
            y,
            pending_wrap,
        },
    }
}
