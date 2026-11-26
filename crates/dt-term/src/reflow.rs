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
    /// Scroll offset that keeps the anchored history row at the top of the view.
    pub offset: usize,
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
    /// Rows emitted so far, to history or the screen.
    total: usize,
    /// Rows sent to history, including those it dropped at its limit.
    to_history: usize,
    /// The next source row is the one shown at the top of a scrolled view.
    mark_anchor: bool,
    /// Output row where that source row starts.
    anchor: Option<usize>,
}

impl Rewrap {
    fn emit(&mut self, wrapped: bool) {
        let mut row = std::mem::take(&mut self.current);
        row.wrapped = wrapped;
        self.open = false;
        self.total += 1;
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
                    self.to_history += 1;
                    self.evicted += 1;
                }
            }
        } else {
            self.history.push(&row);
            self.to_history += 1;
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

    fn take_anchor(&mut self) {
        if self.mark_anchor {
            self.mark_anchor = false;
            self.anchor = Some(self.total);
        }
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
            self.take_anchor();
            self.open = true;
            index += source_width;
        }
        if cursor_x.is_some_and(|x| x >= end) {
            self.record_cursor();
        }
        self.take_anchor();
        if row.wrapped {
            self.open = true;
        } else {
            self.emit(false);
        }
    }

    /// Copies a row of the cursor's line without rewrapping it, cutting or padding it to the
    /// new width like xterm.js. Shells redraw their edit line from the layout they knew before
    /// the resize, so moving the cursor to another row would make them draw over output.
    fn push_verbatim(&mut self, row: &Row, cursor: Option<(usize, bool)>) {
        if self.open {
            self.emit(true);
        }
        let mut out = row.clone();
        if out.cells.len() != self.cols {
            out.cells.resize(self.cols, Cell::default());
            out.extras.retain(|(x, _)| usize::from(*x) < self.cols);
            out.wide_pad = false;
            if let Some(last) = out.cells.last_mut()
                && last.is_wide()
            {
                *last = Cell::default();
            }
        }
        if let Some((x, pending_wrap)) = cursor {
            let next = x + usize::from(pending_wrap);
            self.cursor = Some(if next < self.cols {
                (self.emitted, next, false)
            } else if pending_wrap && x + 1 == self.cols {
                (self.emitted, x, true)
            } else {
                (self.emitted, self.cols - 1, false)
            });
        }
        self.current = out;
        self.open = true;
        self.emit(row.wrapped);
    }
}

/// Rewraps history and screen to `cols`, holding only one decoded block at a time.
/// `anchor` is the history line at the top of a scrolled view.
pub(crate) fn reflow(
    history: History,
    screen: &VecDeque<Row>,
    cursor: TrackedCursor,
    anchor: Option<usize>,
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
        total: 0,
        to_history: 0,
        mark_anchor: false,
        anchor: None,
    };
    let last_content = screen
        .iter()
        .rposition(|row| row.wrapped || row.cells.iter().any(|cell| !cell.is_blank()))
        .unwrap_or(0);
    // Content that reaches the bottom row stays anchored to the bottom, so rows freed by a
    // taller or wider screen come back from scrollback, like xterm.js. Otherwise, such as
    // after `clear`, the top stays put and blank rows are added below.
    wrap.in_screen = last_content.max(cursor.y) + 1 >= screen.len();
    let mut line = 0;
    history.drain(|row| {
        wrap.mark_anchor = anchor == Some(line);
        line += 1;
        wrap.push_source(row, None);
    });
    wrap.in_screen = true;

    // The rows of the logical line that holds the cursor.
    let cursor_y = cursor.y.min(screen.len().saturating_sub(1));
    let mut first = cursor_y;
    while first > 0 && screen[first - 1].wrapped {
        first -= 1;
    }
    let mut end = cursor_y;
    while end + 1 < screen.len() && screen[end].wrapped {
        end += 1;
    }
    let last = last_content.max(end).min(screen.len().saturating_sub(1));
    for (y, row) in screen.iter().enumerate().take(last + 1) {
        if (first..=end).contains(&y) {
            wrap.push_verbatim(
                row,
                (y == cursor_y).then_some((cursor.x, cursor.pending_wrap)),
            );
        } else {
            wrap.push_source(row, None);
        }
    }
    if wrap.open {
        wrap.emit(false);
    }

    let (out_row, x, pending_wrap) =
        wrap.cursor
            .unwrap_or((wrap.emitted.saturating_sub(1), 0, false));
    let y = out_row.saturating_sub(wrap.evicted).min(height - 1);
    // History keeps the last rows it was sent, so the anchor's place in it shifts by the
    // rows it dropped. An anchor that ended on the screen leaves the view at the bottom.
    let kept = wrap.history.len();
    let dropped = wrap.to_history - kept;
    let offset = wrap
        .anchor
        .filter(|&row| row < wrap.to_history)
        .map_or(0, |row| kept - row.saturating_sub(dropped));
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
        offset,
    }
}
