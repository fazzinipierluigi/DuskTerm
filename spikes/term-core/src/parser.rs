//! Terminal state machine driven by `vte`.

use crate::grid::{BOLD, Cell, DEFAULT_COLOR, INVERSE, ITALIC, Row, Style, UNDERLINE, indexed, rgb};
use crate::history::History;
use unicode_width::UnicodeWidthChar;
use vte::{Params, Parser, Perform};

/// Rows changed since the last call to [`Terminal::take_damage`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Damage {
    pub full: bool,
    pub rows: Vec<u16>,
}

struct Screen {
    cols: usize,
    rows: usize,
    grid: Vec<Row>,
    history: History,
    cx: usize,
    cy: usize,
    pending_wrap: bool,
    style: Style,
    dirty: Vec<bool>,
    full_damage: bool,
}

pub struct Terminal {
    parser: Parser,
    screen: Screen,
}

fn join_logical(rows: &[Row]) -> Vec<Vec<Cell>> {
    let mut lines = Vec::new();
    let mut current = Vec::new();
    for row in rows {
        let mut cells = row.cells.as_slice();
        if row.wide_pad {
            cells = &cells[..cells.len().saturating_sub(1)];
        }
        current.extend_from_slice(cells);
        if !row.wrapped {
            while current.last().is_some_and(Cell::is_blank) {
                current.pop();
            }
            lines.push(std::mem::take(&mut current));
        }
    }
    if !current.is_empty() {
        lines.push(current);
    }
    lines
}

fn rewrap(lines: Vec<Vec<Cell>>, cols: usize) -> Vec<Row> {
    let mut rows = Vec::with_capacity(lines.len());
    for line in lines {
        let mut row = Vec::with_capacity(cols.min(line.len()));
        let mut index = 0;
        while index < line.len() {
            let width = if line[index].wide { 2 } else { 1 };
            if row.len() + width > cols {
                let wide_pad = width == 2 && row.len() + 1 == cols;
                if wide_pad {
                    row.push(Cell::default());
                }
                rows.push(Row { cells: std::mem::take(&mut row), wrapped: true, wide_pad });
            }
            row.extend_from_slice(&line[index..(index + width).min(line.len())]);
            index += width;
        }
        rows.push(Row { cells: row, wrapped: false, wide_pad: false });
    }
    rows
}

impl Screen {
    fn mark(&mut self, row: usize) {
        if let Some(flag) = self.dirty.get_mut(row) {
            *flag = true;
        }
    }

    fn scroll_up(&mut self) {
        let row = self.grid.remove(0);
        self.history.push(&row);
        self.grid.push(Row::blank(self.cols));
        self.full_damage = true;
    }

    fn line_feed(&mut self) {
        self.pending_wrap = false;
        if self.cy + 1 == self.rows {
            self.scroll_up();
        } else {
            self.cy += 1;
        }
    }

    fn wrap(&mut self) {
        self.grid[self.cy].wrapped = true;
        self.line_feed();
        self.cx = 0;
    }

    fn clear_cell(&mut self, x: usize, y: usize) {
        let style = Style { fg: DEFAULT_COLOR, flags: 0, bg: self.style.bg };
        self.grid[y].cells[x] = Cell { style, ..Cell::default() };
    }

    fn break_wide_at(&mut self, x: usize) {
        let y = self.cy;
        if self.grid[y].cells[x].spacer && x > 0 {
            self.clear_cell(x - 1, y);
        }
        if self.grid[y].cells[x].wide && x + 1 < self.cols {
            self.clear_cell(x + 1, y);
        }
    }

    fn append_combining(&mut self, c: char) {
        let mut x = if self.pending_wrap { self.cx } else if self.cx > 0 { self.cx - 1 } else { return };
        if self.grid[self.cy].cells[x].spacer && x > 0 {
            x -= 1;
        }
        let cell = &mut self.grid[self.cy].cells[x];
        let mut extra = cell.extra.take().map_or_else(String::new, String::from);
        extra.push(c);
        cell.extra = Some(extra.into_boxed_str());
        self.mark(self.cy);
    }

    fn csi_param(params: &Params, index: usize, default: usize) -> usize {
        params
            .iter()
            .nth(index)
            .and_then(|param| param.first())
            .map_or(default, |&value| if value == 0 { default } else { usize::from(value) })
    }

    fn sgr(&mut self, params: &Params) {
        let values: Vec<u16> = params.iter().flat_map(|param| param.iter().copied()).collect();
        if values.is_empty() {
            self.style = Style::default();
            return;
        }
        let mut index = 0;
        while index < values.len() {
            let value = values[index];
            match value {
                0 => self.style = Style::default(),
                1 => self.style.flags |= BOLD,
                3 => self.style.flags |= ITALIC,
                4 => self.style.flags |= UNDERLINE,
                7 => self.style.flags |= INVERSE,
                22 => self.style.flags &= !BOLD,
                23 => self.style.flags &= !ITALIC,
                24 => self.style.flags &= !UNDERLINE,
                27 => self.style.flags &= !INVERSE,
                30..=37 => self.style.fg = indexed((value - 30) as u8),
                39 => self.style.fg = DEFAULT_COLOR,
                40..=47 => self.style.bg = indexed((value - 40) as u8),
                49 => self.style.bg = DEFAULT_COLOR,
                90..=97 => self.style.fg = indexed((value - 90 + 8) as u8),
                100..=107 => self.style.bg = indexed((value - 100 + 8) as u8),
                38 | 48 => {
                    let color = match values.get(index + 1) {
                        Some(5) => {
                            let color = values.get(index + 2).map(|&n| indexed(n as u8));
                            index += 2;
                            color
                        }
                        Some(2) => {
                            let part = |offset| values.get(index + offset).map_or(0, |&n| n as u8);
                            let color = rgb(part(2), part(3), part(4));
                            index += 4;
                            Some(color)
                        }
                        _ => None,
                    };
                    if let Some(color) = color {
                        if value == 38 {
                            self.style.fg = color;
                        } else {
                            self.style.bg = color;
                        }
                    }
                }
                _ => {}
            }
            index += 1;
        }
    }

    fn erase(&mut self, y: usize, from: usize, to: usize) {
        let to = to.min(self.cols);
        if from < to {
            if from > 0 && self.grid[y].cells[from].spacer {
                self.clear_cell(from - 1, y);
            }
            if to < self.cols && self.grid[y].cells[to].spacer {
                self.clear_cell(to, y);
            }
        }
        for x in from..to {
            self.clear_cell(x, y);
        }
        self.grid[y].wrapped = false;
        self.grid[y].wide_pad = false;
        self.mark(y);
    }

    fn resize(&mut self, cols: usize, rows: usize) {
        let cols = cols.max(2);
        let rows = rows.max(1);
        let mut all = self.history.rows();
        let mut visible = self.grid.clone();
        while visible.last().is_some_and(|row| !row.wrapped && row.cells.iter().all(Cell::is_blank)) {
            visible.pop();
        }
        all.extend(visible);
        let wrapped = rewrap(join_logical(&all), cols);
        let keep = rows - 1;
        let split = wrapped.len().saturating_sub(keep);
        let mut history = History::new(self.history.limit());
        for row in &wrapped[..split] {
            history.push(row);
        }
        let mut grid: Vec<Row> = wrapped[split..].to_vec();
        self.cy = grid.len().min(rows - 1);
        for row in &mut grid {
            row.cells.resize(cols, Cell::default());
        }
        grid.resize(rows, Row::blank(cols));
        self.history = history;
        self.grid = grid;
        self.cols = cols;
        self.rows = rows;
        self.cx = 0;
        self.pending_wrap = false;
        self.dirty = vec![false; rows];
        self.full_damage = true;
    }
}

impl Perform for Screen {
    fn print(&mut self, c: char) {
        let width = c.width().unwrap_or(0);
        if width == 0 {
            self.append_combining(c);
            return;
        }
        if self.pending_wrap {
            self.pending_wrap = false;
            self.wrap();
        }
        if width == 2 && self.cx + 1 >= self.cols {
            self.break_wide_at(self.cx);
            self.clear_cell(self.cx, self.cy);
            self.grid[self.cy].wide_pad = true;
            self.wrap();
        }
        self.break_wide_at(self.cx);
        let style = self.style;
        self.grid[self.cy].cells[self.cx] = Cell { ch: c, extra: None, style, wide: width == 2, spacer: false };
        if width == 2 {
            self.break_wide_at(self.cx + 1);
            self.grid[self.cy].cells[self.cx + 1] = Cell { style, spacer: true, ..Cell::default() };
        }
        if self.cx + width >= self.cols {
            self.grid[self.cy].wide_pad = false;
        }
        self.mark(self.cy);
        self.cx += width;
        if self.cx >= self.cols {
            self.cx = self.cols - 1;
            self.pending_wrap = true;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            b'\n' | 0x0b | 0x0c => self.line_feed(),
            b'\r' => {
                self.cx = 0;
                self.pending_wrap = false;
            }
            0x08 => {
                self.cx = self.cx.saturating_sub(1);
                self.pending_wrap = false;
            }
            b'\t' => {
                self.cx = ((self.cx / 8 + 1) * 8).min(self.cols - 1);
                self.pending_wrap = false;
            }
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore || !intermediates.is_empty() {
            return;
        }
        let first = Self::csi_param(params, 0, 1);
        match action {
            'm' => self.sgr(params),
            'A' => self.cy = self.cy.saturating_sub(first),
            'B' => self.cy = (self.cy + first).min(self.rows - 1),
            'C' => self.cx = (self.cx + first).min(self.cols - 1),
            'D' => self.cx = self.cx.saturating_sub(first),
            'H' | 'f' => {
                self.cy = (first - 1).min(self.rows - 1);
                self.cx = (Self::csi_param(params, 1, 1) - 1).min(self.cols - 1);
            }
            'K' => {
                let y = self.cy;
                match params.iter().next().and_then(|p| p.first()).copied().unwrap_or(0) {
                    0 => self.erase(y, self.cx, self.cols),
                    1 => self.erase(y, 0, self.cx + 1),
                    2 => self.erase(y, 0, self.cols),
                    _ => {}
                }
            }
            'J' => {
                let mode = params.iter().next().and_then(|p| p.first()).copied().unwrap_or(0);
                let range = match mode {
                    0 => {
                        self.erase(self.cy, self.cx, self.cols);
                        self.cy + 1..self.rows
                    }
                    1 => {
                        self.erase(self.cy, 0, self.cx + 1);
                        0..self.cy
                    }
                    2 => 0..self.rows,
                    _ => 0..0,
                };
                for y in range {
                    self.erase(y, 0, self.cols);
                }
            }
            _ => return,
        }
        if action != 'm' {
            self.pending_wrap = false;
        }
    }
}

impl Terminal {
    #[must_use]
    pub fn new(cols: u16, rows: u16, history: usize) -> Self {
        let (cols, rows) = (usize::from(cols.max(2)), usize::from(rows.max(1)));
        Self {
            parser: Parser::new(),
            screen: Screen {
                cols,
                rows,
                grid: vec![Row::blank(cols); rows],
                history: History::new(history),
                cx: 0,
                cy: 0,
                pending_wrap: false,
                style: Style::default(),
                dirty: vec![false; rows],
                full_damage: true,
            },
        }
    }

    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.advance(&mut self.screen, bytes);
    }

    pub fn resize(&mut self, cols: u16, rows: u16) {
        self.screen.resize(usize::from(cols), usize::from(rows));
    }

    /// Current grid size as `(cols, rows)`.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        (self.screen.cols as u16, self.screen.rows as u16)
    }

    #[must_use]
    pub fn visible_row(&self, y: u16) -> &[Cell] {
        &self.screen.grid[usize::from(y)].cells
    }

    pub fn take_damage(&mut self) -> Damage {
        let screen = &mut self.screen;
        let rows = screen
            .dirty
            .iter_mut()
            .enumerate()
            .filter_map(|(y, dirty)| std::mem::take(dirty).then_some(y as u16))
            .collect();
        Damage { full: std::mem::take(&mut screen.full_damage), rows }
    }

    #[must_use]
    pub fn history_len(&self) -> usize {
        self.screen.history.len()
    }

    #[must_use]
    pub fn history_text(&self, line: usize) -> String {
        self.screen.history.row(line).text()
    }

    #[must_use]
    pub fn history_row(&self, line: usize) -> Vec<Cell> {
        self.screen.history.row(line).cells
    }

    #[must_use]
    pub fn history_wrapped(&self, line: usize) -> bool {
        self.screen.history.row(line).wrapped
    }

    #[must_use]
    pub fn history_heap_bytes(&self) -> usize {
        self.screen.history.heap_bytes()
    }

    #[must_use]
    pub fn logical_lines(&self) -> Vec<String> {
        let mut rows = self.screen.history.rows();
        rows.extend(self.screen.grid.iter().cloned());
        let mut lines: Vec<String> = join_logical(&rows)
            .iter()
            .map(|line| {
                let text: String = line.iter().map(Cell::text).collect();
                text.trim_end_matches(' ').to_owned()
            })
            .collect();
        while lines.last().is_some_and(String::is_empty) {
            lines.pop();
        }
        lines
    }
}
