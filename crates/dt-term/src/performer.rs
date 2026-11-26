//! `vte` callbacks and screen operations.

use crate::cell::{COMBINING, Cell, SPACER, WIDE};
use crate::grid::{Grid, Row};
use crate::history::History;
use crate::integration::{BlockMarks, decode_cwd, is_safe_link};
use crate::modes::{CursorShape, CursorState, Modes, MouseMode};
use crate::reflow::{TrackedCursor, reflow};
use crate::selection::Point;
use crate::style::{
    BLINK, BOLD, DEFAULT_COLOR, DIM, HIDDEN, INVERSE, ITALIC, STRIKE, Style, UNDERLINE, indexed,
    rgb,
};
use crate::terminal::{Damage, TermEvent, TerminalConfig};
use std::collections::HashMap;
use std::time::Instant;
use unicode_width::UnicodeWidthChar;
use vte::{Params, Perform};

const MAX_TITLE_BYTES: usize = 4096;
/// A notification's title or body beyond this is cut.
const MAX_NOTIFY_BYTES: usize = 1024;
const MAX_REPLY_BYTES: usize = 64 * 1024;
const MAX_EVENTS: usize = 1024;
const MAX_LINKS: usize = 4096;
const MAX_URI_BYTES: usize = 2048;

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Charset {
    #[default]
    Ascii,
    LineDrawing,
}

#[derive(Clone, Copy, Debug)]
struct SavedCursor {
    x: usize,
    y: usize,
    pen: Style,
    origin: bool,
    autowrap: bool,
    charsets: [Charset; 2],
    active_charset: usize,
    pending_wrap: bool,
}

pub(crate) struct State {
    pub grid: Grid,
    other: Grid,
    pub alt_active: bool,
    pub modes: Modes,
    pub replies: Vec<u8>,
    pub events: Vec<TermEvent>,
    x: usize,
    y: usize,
    pending_wrap: bool,
    pen: Style,
    top: usize,
    bottom: usize,
    tabs: Vec<bool>,
    charsets: [Charset; 2],
    active_charset: usize,
    saved: [Option<SavedCursor>; 2],
    cursor_visible: bool,
    cursor_shape: CursorShape,
    cursor_blinking: bool,
    /// The user's cursor style, used until an application sets one with DECSCUSR.
    default_cursor: (CursorShape, bool),
    cursor_custom: bool,
    dirty: Vec<bool>,
    full_damage: bool,
    pub history: History,
    pub scroll_offset: usize,
    pub links: Vec<Box<str>>,
    link_ids: HashMap<Box<str>, u16>,
    current_link: u16,
    pub marks: BlockMarks,
}

fn default_tabs(cols: usize) -> Vec<bool> {
    (0..cols).map(|x| x > 0 && x % 8 == 0).collect()
}

fn line_drawing(ch: char) -> char {
    match ch {
        '`' => '◆',
        'a' => '▒',
        'b' => '␉',
        'c' => '␌',
        'd' => '␍',
        'e' => '␊',
        'f' => '°',
        'g' => '±',
        'h' => '␤',
        'i' => '␋',
        'j' => '┘',
        'k' => '┐',
        'l' => '┌',
        'm' => '└',
        'n' => '┼',
        'o' => '⎺',
        'p' => '⎻',
        'q' => '─',
        'r' => '⎼',
        's' => '⎽',
        't' => '├',
        'u' => '┤',
        'v' => '┴',
        'w' => '┬',
        'x' => '│',
        'y' => '≤',
        'z' => '≥',
        '{' => 'π',
        '|' => '≠',
        '}' => '£',
        '~' => '·',
        other => other,
    }
}

fn param(params: &Params, index: usize, default: usize) -> usize {
    params
        .iter()
        .nth(index)
        .and_then(|group| group.first())
        .map_or(default, |&value| {
            if value == 0 {
                default
            } else {
                usize::from(value)
            }
        })
}

fn raw_param(params: &Params, index: usize) -> u16 {
    params
        .iter()
        .nth(index)
        .and_then(|group| group.first())
        .copied()
        .unwrap_or(0)
}

fn resize_plain(grid: &mut Grid, cols: usize, rows: usize) {
    for row in &mut grid.rows {
        row.cells.resize(cols, Cell::default());
        row.extras.retain(|(x, _)| usize::from(*x) < cols);
        if row.cells[cols - 1].is_wide() {
            row.put(cols - 1, Cell::default());
        }
        if row.cells[0].is_spacer() {
            row.put(0, Cell::default());
        }
        row.wrapped = false;
        row.wide_pad = false;
    }
    grid.rows.truncate(rows);
    while grid.rows.len() < rows {
        grid.rows.push_back(Row::blank(cols, DEFAULT_COLOR));
    }
    grid.cols = cols;
}

fn extended_color(values: &[u16]) -> Option<u32> {
    match values {
        [5, index, ..] => Some(indexed(*index as u8)),
        [2, _, red, green, blue, ..] | [2, red, green, blue] => {
            Some(rgb(*red as u8, *green as u8, *blue as u8))
        }
        _ => None,
    }
}

impl State {
    pub fn new(config: TerminalConfig) -> Self {
        let cols = usize::from(config.cols.max(1));
        let rows = usize::from(config.rows.max(1));
        Self {
            grid: Grid::new(cols, rows),
            other: Grid::new(cols, rows),
            alt_active: false,
            modes: Modes::default(),
            replies: Vec::new(),
            events: Vec::new(),
            x: 0,
            y: 0,
            pending_wrap: false,
            pen: Style::default(),
            top: 0,
            bottom: rows - 1,
            tabs: default_tabs(cols),
            charsets: [Charset::Ascii; 2],
            active_charset: 0,
            saved: [None, None],
            cursor_visible: true,
            cursor_shape: CursorShape::Block,
            cursor_blinking: false,
            default_cursor: (CursorShape::Block, false),
            cursor_custom: false,
            dirty: vec![false; rows],
            full_damage: true,
            history: History::new(config.scrollback),
            scroll_offset: 0,
            links: Vec::new(),
            link_ids: HashMap::new(),
            current_link: 0,
            marks: BlockMarks::default(),
        }
    }

    pub fn cursor_state(&self) -> CursorState {
        CursorState {
            x: self.x as u16,
            y: self.y as u16,
            visible: self.cursor_visible,
            shape: self.cursor_shape,
            blinking: self.cursor_blinking,
        }
    }

    pub fn mark_all(&mut self) {
        self.full_damage = true;
    }

    pub fn take_damage(&mut self) -> Damage {
        let rows = self
            .dirty
            .iter_mut()
            .enumerate()
            .filter_map(|(y, dirty)| std::mem::take(dirty).then_some(y as u16))
            .collect();
        Damage {
            full: std::mem::take(&mut self.full_damage),
            rows,
        }
    }

    /// Changes the grid size, reflowing the primary screen and its history.
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let cols = usize::from(cols.max(1));
        let rows = usize::from(rows.max(1));
        if cols == self.cols() && rows == self.rows() {
            return;
        }
        let tracked = if self.alt_active {
            self.saved[0].map_or(
                TrackedCursor {
                    x: 0,
                    y: 0,
                    pending_wrap: false,
                },
                |saved| TrackedCursor {
                    x: saved.x,
                    y: saved.y,
                    pending_wrap: saved.pending_wrap,
                },
            )
        } else {
            TrackedCursor {
                x: self.x,
                y: self.y,
                pending_wrap: self.pending_wrap,
            }
        };
        let limit = self.history.limit();
        let history = std::mem::replace(&mut self.history, History::new(limit));
        let primary = if self.alt_active {
            &mut self.other
        } else {
            &mut self.grid
        };
        let anchor =
            (self.scroll_offset > 0).then(|| history.len().saturating_sub(self.scroll_offset));
        let result = reflow(history, &primary.rows, tracked, anchor, cols, rows);
        primary.rows = result.rows;
        primary.cols = cols;
        self.history = result.history;
        let alternate = if self.alt_active {
            &mut self.grid
        } else {
            &mut self.other
        };
        resize_plain(alternate, cols, rows);
        if self.alt_active {
            if let Some(saved) = &mut self.saved[0] {
                saved.x = result.cursor.x;
                saved.y = result.cursor.y;
                saved.pending_wrap = result.cursor.pending_wrap;
            }
            self.x = self.x.min(cols - 1);
            self.y = self.y.min(rows - 1);
            self.pending_wrap = false;
        } else {
            self.x = result.cursor.x;
            self.y = result.cursor.y;
            self.pending_wrap = result.cursor.pending_wrap;
        }
        self.top = 0;
        self.bottom = rows - 1;
        let old_tabs = std::mem::replace(&mut self.tabs, default_tabs(cols));
        for (slot, value) in self.tabs.iter_mut().zip(old_tabs) {
            *slot = value;
        }
        self.dirty = vec![false; rows];
        self.full_damage = true;
        self.scroll_offset = result.offset.min(self.history.len());
        self.marks = BlockMarks::default();
    }

    fn mark(&mut self, y: usize) {
        if let Some(flag) = self.dirty.get_mut(y) {
            *flag = true;
        }
    }

    fn reply(&mut self, bytes: &[u8]) {
        if self.replies.len() + bytes.len() <= MAX_REPLY_BYTES {
            self.replies.extend_from_slice(bytes);
        }
    }

    fn event(&mut self, event: TermEvent) {
        if self.events.len() < MAX_EVENTS {
            self.events.push(event);
        }
    }

    fn cols(&self) -> usize {
        self.grid.cols
    }

    fn rows(&self) -> usize {
        self.grid.height()
    }

    fn scroll_up(&mut self, count: usize) {
        let height = self.bottom - self.top + 1;
        let bg = self.pen.bg;
        let cols = self.cols();
        for _ in 0..count.min(height) {
            if let Some(mut row) = self.grid.rows.remove(self.top) {
                if self.top == 0 && !self.alt_active {
                    self.history.push(&row);
                    if self.scroll_offset > 0 {
                        self.scroll_offset = (self.scroll_offset + 1).min(self.history.len());
                    }
                }
                row.reset(bg);
                self.grid.rows.insert(self.bottom, row);
            } else {
                self.grid.rows.insert(self.bottom, Row::blank(cols, bg));
            }
        }
        self.full_damage = true;
    }

    fn scroll_down(&mut self, count: usize) {
        let height = self.bottom - self.top + 1;
        let bg = self.pen.bg;
        let cols = self.cols();
        for _ in 0..count.min(height) {
            if let Some(mut row) = self.grid.rows.remove(self.bottom) {
                row.reset(bg);
                self.grid.rows.insert(self.top, row);
            } else {
                self.grid.rows.insert(self.top, Row::blank(cols, bg));
            }
        }
        self.full_damage = true;
    }

    fn line_feed(&mut self) {
        self.pending_wrap = false;
        if self.y == self.bottom {
            self.scroll_up(1);
        } else if self.y + 1 < self.rows() {
            self.y += 1;
        }
    }

    fn reverse_index(&mut self) {
        self.pending_wrap = false;
        if self.y == self.top {
            self.scroll_down(1);
        } else {
            self.y = self.y.saturating_sub(1);
        }
    }

    fn wrap(&mut self) {
        self.grid.rows[self.y].wrapped = true;
        self.line_feed();
        self.x = 0;
    }

    fn append_combining(&mut self, mark: char) {
        let mut x = if self.pending_wrap {
            self.x
        } else if self.x > 0 {
            self.x - 1
        } else {
            return;
        };
        let row = &mut self.grid.rows[self.y];
        if row.cells[x].is_spacer() && x > 0 {
            x -= 1;
        }
        row.append_combining(x, mark);
        self.mark(self.y);
    }

    fn set_cursor(&mut self, x: usize, y: usize) {
        let (min_y, max_y) = if self.modes.origin {
            (self.top, self.bottom)
        } else {
            (0, self.rows() - 1)
        };
        let base = if self.modes.origin { self.top } else { 0 };
        self.y = (base + y).clamp(min_y, max_y);
        self.x = x.min(self.cols() - 1);
        self.pending_wrap = false;
    }

    fn next_tab(&mut self, count: usize) {
        for _ in 0..count {
            let last = self.cols() - 1;
            self.x = (self.x + 1..=last).find(|&x| self.tabs[x]).unwrap_or(last);
        }
        self.pending_wrap = false;
    }

    fn previous_tab(&mut self, count: usize) {
        for _ in 0..count {
            self.x = (1..self.x).rev().find(|&x| self.tabs[x]).unwrap_or(0);
        }
        self.pending_wrap = false;
    }

    fn sgr(&mut self, params: &Params) {
        let groups: Vec<&[u16]> = params.iter().collect();
        if groups.is_empty() {
            self.pen = Style::default();
            return;
        }
        let mut index = 0;
        while index < groups.len() {
            let group = groups[index];
            let value = group.first().copied().unwrap_or(0);
            match value {
                0 => self.pen = Style::default(),
                1 => self.pen.flags |= BOLD,
                2 => self.pen.flags |= DIM,
                3 => self.pen.flags |= ITALIC,
                4 => {
                    if group.get(1) == Some(&0) {
                        self.pen.flags &= !UNDERLINE;
                    } else {
                        self.pen.flags |= UNDERLINE;
                    }
                }
                5 | 6 => self.pen.flags |= BLINK,
                7 => self.pen.flags |= INVERSE,
                8 => self.pen.flags |= HIDDEN,
                9 => self.pen.flags |= STRIKE,
                21 => self.pen.flags |= UNDERLINE,
                22 => self.pen.flags &= !(BOLD | DIM),
                23 => self.pen.flags &= !ITALIC,
                24 => self.pen.flags &= !UNDERLINE,
                25 => self.pen.flags &= !BLINK,
                27 => self.pen.flags &= !INVERSE,
                28 => self.pen.flags &= !HIDDEN,
                29 => self.pen.flags &= !STRIKE,
                30..=37 => self.pen.fg = indexed((value - 30) as u8),
                39 => self.pen.fg = DEFAULT_COLOR,
                40..=47 => self.pen.bg = indexed((value - 40) as u8),
                49 => self.pen.bg = DEFAULT_COLOR,
                90..=97 => self.pen.fg = indexed((value - 90 + 8) as u8),
                100..=107 => self.pen.bg = indexed((value - 100 + 8) as u8),
                38 | 48 => {
                    let color = if group.len() > 1 {
                        extended_color(&group[1..])
                    } else {
                        let rest: Vec<u16> = groups[index + 1..]
                            .iter()
                            .take(4)
                            .map(|g| g.first().copied().unwrap_or(0))
                            .collect();
                        let color = extended_color(&rest);
                        index += match rest.first() {
                            Some(5) => 2,
                            Some(2) => 4,
                            _ => 0,
                        };
                        color
                    };
                    if let Some(color) = color {
                        if value == 38 {
                            self.pen.fg = color;
                        } else {
                            self.pen.bg = color;
                        }
                    }
                }
                _ => {}
            }
            index += 1;
        }
    }

    fn erase_line(&mut self, mode: u16) {
        let (y, x, cols, bg) = (self.y, self.x, self.cols(), self.pen.bg);
        let (from, to) = match mode {
            0 => (x, cols),
            1 => (0, x + 1),
            2 => (0, cols),
            _ => return,
        };
        let row = &mut self.grid.rows[y];
        row.clear_range(from, to, bg);
        if to == cols {
            row.wrapped = false;
            // A row cleared from its first column no longer continues the row above, like
            // xterm.js. Shells redraw prompts this way after a resize.
            if from == 0
                && let Some(above) = y.checked_sub(1)
            {
                self.grid.rows[above].wrapped = false;
            }
        }
        self.mark(y);
        self.pending_wrap = false;
    }

    fn erase_display(&mut self, mode: u16) {
        let (cols, rows, bg) = (self.cols(), self.rows(), self.pen.bg);
        let range = match mode {
            0 => {
                self.erase_line(0);
                self.y + 1..rows
            }
            1 => {
                self.erase_line(1);
                0..self.y
            }
            2 => 0..rows,
            3 => {
                self.history.clear();
                self.scroll_offset = 0;
                self.full_damage = true;
                return;
            }
            _ => return,
        };
        for y in range {
            let row = &mut self.grid.rows[y];
            row.clear_range(0, cols, bg);
            row.wrapped = false;
            self.mark(y);
        }
        self.pending_wrap = false;
    }

    fn insert_lines(&mut self, count: usize) {
        if self.y < self.top || self.y > self.bottom {
            return;
        }
        let top = self.top;
        self.top = self.y;
        self.scroll_down(count);
        self.top = top;
        self.x = 0;
        self.pending_wrap = false;
    }

    fn delete_lines(&mut self, count: usize) {
        if self.y < self.top || self.y > self.bottom {
            return;
        }
        let top = self.top;
        self.top = self.y;
        self.scroll_up(count);
        self.top = top;
        self.x = 0;
        self.pending_wrap = false;
    }

    fn save_cursor(&mut self) {
        let slot = usize::from(self.alt_active);
        self.saved[slot] = Some(SavedCursor {
            x: self.x,
            y: self.y,
            pen: self.pen,
            origin: self.modes.origin,
            autowrap: self.modes.autowrap,
            charsets: self.charsets,
            active_charset: self.active_charset,
            pending_wrap: self.pending_wrap,
        });
    }

    fn restore_cursor(&mut self) {
        let slot = usize::from(self.alt_active);
        let saved = self.saved[slot].unwrap_or(SavedCursor {
            x: 0,
            y: 0,
            pen: Style::default(),
            origin: false,
            autowrap: true,
            charsets: [Charset::Ascii; 2],
            active_charset: 0,
            pending_wrap: false,
        });
        self.x = saved.x.min(self.cols() - 1);
        self.y = saved.y.min(self.rows() - 1);
        self.pen = saved.pen;
        self.modes.origin = saved.origin;
        self.modes.autowrap = saved.autowrap;
        self.charsets = saved.charsets;
        self.active_charset = saved.active_charset;
        self.pending_wrap = saved.pending_wrap && self.x == self.cols() - 1;
    }

    fn enter_alt(&mut self, clear: bool) {
        if !self.alt_active {
            std::mem::swap(&mut self.grid, &mut self.other);
            self.alt_active = true;
        }
        if clear {
            let bg = self.pen.bg;
            for row in &mut self.grid.rows {
                row.reset(bg);
            }
        }
        self.full_damage = true;
    }

    fn leave_alt(&mut self, clear: bool) {
        if self.alt_active {
            if clear {
                for row in &mut self.grid.rows {
                    row.reset(DEFAULT_COLOR);
                }
            }
            std::mem::swap(&mut self.grid, &mut self.other);
            self.alt_active = false;
        }
        self.full_damage = true;
    }

    fn set_private_mode(&mut self, mode: u16, enabled: bool) {
        match mode {
            1 => self.modes.application_cursor = enabled,
            5 => {
                self.modes.reverse_video = enabled;
                self.full_damage = true;
            }
            6 => {
                self.modes.origin = enabled;
                self.set_cursor(0, 0);
            }
            7 => self.modes.autowrap = enabled,
            12 => self.cursor_blinking = enabled,
            25 => self.cursor_visible = enabled,
            47 => {
                if enabled {
                    self.enter_alt(false);
                } else {
                    self.leave_alt(false);
                }
            }
            1047 => {
                if enabled {
                    self.enter_alt(true);
                } else {
                    self.leave_alt(true);
                }
            }
            1048 => {
                if enabled {
                    self.save_cursor();
                } else {
                    self.restore_cursor();
                }
            }
            1049 => {
                if enabled {
                    self.save_cursor();
                    self.enter_alt(true);
                } else {
                    self.leave_alt(true);
                    self.restore_cursor();
                }
            }
            1000 => {
                self.modes.mouse = if enabled {
                    MouseMode::Press
                } else {
                    MouseMode::Off
                }
            }
            1002 => {
                self.modes.mouse = if enabled {
                    MouseMode::Drag
                } else {
                    MouseMode::Off
                }
            }
            1003 => {
                self.modes.mouse = if enabled {
                    MouseMode::Any
                } else {
                    MouseMode::Off
                }
            }
            1004 => self.modes.focus_reporting = enabled,
            1006 => self.modes.mouse_sgr = enabled,
            2004 => self.modes.bracketed_paste = enabled,
            _ => {}
        }
    }

    fn soft_reset(&mut self) {
        self.pen = Style::default();
        self.modes.origin = false;
        self.modes.insert = false;
        self.modes.autowrap = true;
        self.modes.application_cursor = false;
        self.modes.application_keypad = false;
        self.cursor_visible = true;
        self.top = 0;
        self.bottom = self.rows() - 1;
        self.charsets = [Charset::Ascii; 2];
        self.active_charset = 0;
        self.pending_wrap = false;
    }

    fn full_reset(&mut self) {
        if self.alt_active {
            self.leave_alt(true);
        }
        let (cols, rows) = (self.cols(), self.rows());
        self.grid = Grid::new(cols, rows);
        self.other = Grid::new(cols, rows);
        self.modes = Modes::default();
        self.pen = Style::default();
        self.x = 0;
        self.y = 0;
        self.pending_wrap = false;
        self.top = 0;
        self.bottom = rows - 1;
        self.tabs = default_tabs(cols);
        self.charsets = [Charset::Ascii; 2];
        self.active_charset = 0;
        self.saved = [None, None];
        self.links.clear();
        self.link_ids.clear();
        self.current_link = 0;
        self.marks = BlockMarks::default();
        self.history.clear();
        self.scroll_offset = 0;
        self.cursor_visible = true;
        self.cursor_custom = false;
        (self.cursor_shape, self.cursor_blinking) = self.default_cursor;
        self.full_damage = true;
    }

    fn device_status(&mut self, mode: u16, private: bool) {
        match mode {
            5 => self.reply(b"\x1b[0n"),
            6 => {
                let base = if self.modes.origin { self.top } else { 0 };
                let row = (self.y + 1).saturating_sub(base).max(1);
                let text = if private {
                    format!("\x1b[?{row};{}R", self.x + 1)
                } else {
                    format!("\x1b[{row};{}R", self.x + 1)
                };
                self.reply(text.as_bytes());
            }
            _ => {}
        }
    }

    fn private_csi(&mut self, params: &Params, action: char) {
        match action {
            'h' | 'l' => {
                for group in params {
                    if let Some(&mode) = group.first() {
                        self.set_private_mode(mode, action == 'h');
                    }
                }
            }
            'n' => self.device_status(raw_param(params, 0), true),
            _ => {}
        }
    }

    /// Sets the user's cursor style; it shows unless an application chose its own.
    pub fn set_default_cursor(&mut self, shape: CursorShape, blinking: bool) {
        self.default_cursor = (shape, blinking);
        if !self.cursor_custom {
            (self.cursor_shape, self.cursor_blinking) = self.default_cursor;
        }
    }

    fn set_cursor_style(&mut self, value: u16) {
        if value == 0 {
            self.cursor_custom = false;
            (self.cursor_shape, self.cursor_blinking) = self.default_cursor;
            return;
        }
        let (shape, blinking) = match value {
            1 => (CursorShape::Block, true),
            2 => (CursorShape::Block, false),
            3 => (CursorShape::Underline, true),
            4 => (CursorShape::Underline, false),
            5 => (CursorShape::Bar, true),
            6 => (CursorShape::Bar, false),
            _ => return,
        };
        self.cursor_custom = true;
        self.cursor_shape = shape;
        self.cursor_blinking = blinking;
    }

    fn set_scroll_region(&mut self, params: &Params) {
        let rows = self.rows();
        let top = param(params, 0, 1) - 1;
        let bottom = param(params, 1, rows).min(rows) - 1;
        if top < bottom {
            self.top = top;
            self.bottom = bottom;
            self.set_cursor(0, 0);
        }
    }

    fn csi(&mut self, params: &Params, action: char) {
        let first = param(params, 0, 1);
        let (cols, rows) = (self.cols(), self.rows());
        match action {
            '@' => {
                let (y, x, bg) = (self.y, self.x, self.pen.bg);
                self.grid.rows[y].insert_blanks(x, first, bg);
                self.mark(y);
                self.pending_wrap = false;
            }
            'A' => {
                let floor = if self.y >= self.top { self.top } else { 0 };
                self.y = self.y.saturating_sub(first).max(floor);
                self.pending_wrap = false;
            }
            'B' | 'e' => {
                let ceiling = if self.y <= self.bottom {
                    self.bottom
                } else {
                    rows - 1
                };
                self.y = (self.y + first).min(ceiling);
                self.pending_wrap = false;
            }
            'C' | 'a' => {
                self.x = (self.x + first).min(cols - 1);
                self.pending_wrap = false;
            }
            'D' => {
                self.x = self.x.saturating_sub(first);
                self.pending_wrap = false;
            }
            'E' => {
                let ceiling = if self.y <= self.bottom {
                    self.bottom
                } else {
                    rows - 1
                };
                self.y = (self.y + first).min(ceiling);
                self.x = 0;
                self.pending_wrap = false;
            }
            'F' => {
                let floor = if self.y >= self.top { self.top } else { 0 };
                self.y = self.y.saturating_sub(first).max(floor);
                self.x = 0;
                self.pending_wrap = false;
            }
            'G' | '`' => {
                self.x = (first - 1).min(cols - 1);
                self.pending_wrap = false;
            }
            'H' | 'f' => self.set_cursor(param(params, 1, 1) - 1, first - 1),
            'I' => self.next_tab(first),
            'J' => self.erase_display(raw_param(params, 0)),
            'K' => self.erase_line(raw_param(params, 0)),
            'L' => self.insert_lines(first),
            'M' => self.delete_lines(first),
            'P' => {
                let (y, x, bg) = (self.y, self.x, self.pen.bg);
                self.grid.rows[y].delete_cells(x, first, bg);
                self.mark(y);
                self.pending_wrap = false;
            }
            'S' => self.scroll_up(first),
            'T' => self.scroll_down(first),
            'X' => {
                let (y, x, bg) = (self.y, self.x, self.pen.bg);
                self.grid.rows[y].clear_range(x, x + first, bg);
                self.mark(y);
                self.pending_wrap = false;
            }
            'Z' => self.previous_tab(first),
            'c' if raw_param(params, 0) == 0 => self.reply(b"\x1b[?62;22c"),
            'd' => {
                let x = self.x;
                self.set_cursor(x, first - 1);
            }
            'g' => match raw_param(params, 0) {
                0 => self.tabs[self.x] = false,
                3 => self.tabs.fill(false),
                _ => {}
            },
            'h' | 'l' => {
                let enabled = action == 'h';
                for group in params {
                    match group.first() {
                        Some(4) => self.modes.insert = enabled,
                        Some(20) => self.modes.newline = enabled,
                        _ => {}
                    }
                }
            }
            'm' => self.sgr(params),
            'n' => self.device_status(raw_param(params, 0), false),
            'r' => self.set_scroll_region(params),
            's' => self.save_cursor(),
            'u' => self.restore_cursor(),
            _ => {}
        }
    }

    fn cursor_point(&self) -> Point {
        Point {
            line: self.history.total() + self.y as u64,
            col: self.x as u16,
        }
    }

    fn set_hyperlink(&mut self, uri: &[u8]) {
        self.current_link = 0;
        let Ok(uri) = std::str::from_utf8(uri) else {
            return;
        };
        if uri.is_empty() || uri.len() > MAX_URI_BYTES || !is_safe_link(uri) {
            return;
        }
        if let Some(&id) = self.link_ids.get(uri) {
            self.current_link = id;
        } else if self.links.len() < MAX_LINKS {
            self.links.push(uri.into());
            let id = self.links.len() as u16;
            self.link_ids.insert(uri.into(), id);
            self.current_link = id;
        }
    }

    fn shell_mark(&mut self, params: &[&[u8]]) {
        let point = self.cursor_point();
        match params.get(1).copied() {
            Some(b"A") => {
                self.marks = BlockMarks::default();
                self.event(TermEvent::Prompt);
            }
            Some(b"B") => self.marks.command_start = Some(point),
            Some(b"C") => {
                self.marks.output_start = Some(point);
                self.marks.started = Some(Instant::now());
                self.event(TermEvent::CommandStart);
            }
            Some(b"D") => {
                let exit = params
                    .get(2)
                    .and_then(|raw| std::str::from_utf8(raw).ok())
                    .and_then(|raw| raw.parse().ok());
                self.marks.output_end = Some(point);
                self.marks.exit = exit;
                self.marks.duration = self.marks.started.map(|started| started.elapsed());
                self.event(TermEvent::CommandEnd { exit });
            }
            _ => {}
        }
    }

    fn progress(&mut self, params: &[&[u8]]) {
        let number = |index: usize| {
            params
                .get(index)
                .and_then(|raw| std::str::from_utf8(raw).ok())
                .and_then(|raw| raw.parse::<u16>().ok())
        };
        if params.get(1).copied() == Some(b"4".as_slice())
            && let Some(state) = number(2).filter(|state| *state <= 4)
        {
            let percent = number(3).unwrap_or(0).min(100) as u8;
            self.event(TermEvent::Progress {
                state: state as u8,
                percent,
            });
        }
    }

    /// A notification from untrusted output: control characters dropped, each text capped.
    fn notify(&mut self, title: &[u8], body: &[u8]) {
        let clean = |raw: &[u8]| {
            let text = String::from_utf8_lossy(raw);
            let mut end = text.len().min(MAX_NOTIFY_BYTES);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            text[..end]
                .chars()
                .filter(|ch| !ch.is_control())
                .collect::<String>()
                .trim()
                .to_owned()
        };
        let (title, body) = (clean(title), clean(body));
        if !title.is_empty() || !body.is_empty() {
            self.event(TermEvent::Notify { title, body });
        }
    }

    fn osc(&mut self, params: &[&[u8]]) {
        let Some(&code) = params.first() else { return };
        match code {
            b"7" => {
                if let Some(path) = params.get(1).and_then(|uri| decode_cwd(uri)) {
                    self.event(TermEvent::Cwd(path));
                }
                return;
            }
            b"8" => {
                let uri = if params.len() > 2 {
                    params[2..].join(&b';')
                } else {
                    Vec::new()
                };
                self.set_hyperlink(&uri);
                return;
            }
            b"9" => {
                // ConEmu's `9;<number>;…` commands (progress is `9;4`) are no notifications.
                let numeric = params
                    .get(1)
                    .is_some_and(|first| !first.is_empty() && first.iter().all(u8::is_ascii_digit));
                if numeric {
                    self.progress(params);
                } else if params.len() > 1 {
                    self.notify(&[], &params[1..].join(&b';'));
                }
                return;
            }
            b"777" => {
                if params.get(1).copied() == Some(b"notify".as_slice()) {
                    let title = params.get(2).copied().unwrap_or_default();
                    let body = if params.len() > 3 {
                        params[3..].join(&b';')
                    } else {
                        Vec::new()
                    };
                    self.notify(title, &body);
                }
                return;
            }
            b"133" => {
                self.shell_mark(params);
                return;
            }
            b"1337" => {
                // iTerm2's `CurrentDir=<path>`, which Tabby reads for its SFTP panel.
                let joined = params[1..].join(&b';');
                if let Some(path) = joined
                    .strip_prefix(b"CurrentDir=")
                    .and_then(|path| std::str::from_utf8(path).ok())
                    .filter(|path| path.starts_with('/') && path.len() <= MAX_TITLE_BYTES)
                {
                    self.event(TermEvent::Cwd(path.to_owned()));
                }
                return;
            }
            _ => {}
        }
        if matches!(code, b"0" | b"2") && params.len() > 1 {
            let joined = params[1..].join(&b';');
            let text = String::from_utf8_lossy(&joined);
            let mut end = text.len().min(MAX_TITLE_BYTES);
            while !text.is_char_boundary(end) {
                end -= 1;
            }
            let clean: String = text[..end].chars().filter(|ch| !ch.is_control()).collect();
            self.event(TermEvent::Title(clean));
        }
    }
}

impl Perform for State {
    fn print(&mut self, c: char) {
        if c == '\x7f' {
            return;
        }
        // Fast path for plain ASCII over simple cells, the dominant case in bulk output.
        if c.is_ascii()
            && !self.pending_wrap
            && !self.modes.insert
            && self.charsets[self.active_charset] == Charset::Ascii
        {
            let (x, y, pen, link) = (self.x, self.y, self.pen, self.current_link);
            let row = &mut self.grid.rows[y];
            let target = &mut row.cells[x];
            if target.flags & (WIDE | SPACER | COMBINING) == 0 {
                *target = Cell::styled(c, pen, 0, link);
                if x + 1 < self.grid.cols {
                    self.x = x + 1;
                } else {
                    row.wide_pad = false;
                    self.pending_wrap = self.modes.autowrap;
                }
                self.dirty[y] = true;
                return;
            }
        }
        let c = if self.charsets[self.active_charset] == Charset::LineDrawing {
            line_drawing(c)
        } else {
            c
        };
        let width = c.width().unwrap_or(0);
        if width == 0 {
            self.append_combining(c);
            return;
        }
        let cols = self.cols();
        if width > cols {
            return;
        }
        if self.pending_wrap {
            self.pending_wrap = false;
            if self.modes.autowrap {
                self.wrap();
            }
        }
        if width == 2 && self.x + 1 >= cols {
            if self.modes.autowrap {
                let (x, y, bg) = (self.x, self.y, self.pen.bg);
                let row = &mut self.grid.rows[y];
                row.clear_range(x, x + 1, bg);
                row.wide_pad = true;
                self.wrap();
            } else {
                self.x = cols - 2;
            }
        }
        let (x, y, pen, link) = (self.x, self.y, self.pen, self.current_link);
        let row = &mut self.grid.rows[y];
        if self.modes.insert {
            row.insert_blanks(x, width, pen.bg);
        }
        row.clear_range(x, x + width, pen.bg);
        if width == 2 {
            row.put(x, Cell::styled(c, pen, WIDE, link));
            row.put(x + 1, Cell::styled(' ', pen, SPACER, link));
        } else {
            row.put(x, Cell::styled(c, pen, 0, link));
        }
        self.mark(y);
        self.x += width;
        if self.x >= cols {
            self.x = cols - 1;
            self.pending_wrap = self.modes.autowrap;
        }
    }

    fn execute(&mut self, byte: u8) {
        match byte {
            0x07 => self.event(TermEvent::Bell),
            0x08 => {
                self.x = self.x.saturating_sub(1);
                self.pending_wrap = false;
            }
            b'\t' => self.next_tab(1),
            b'\n' | 0x0b | 0x0c => {
                self.line_feed();
                if self.modes.newline {
                    self.x = 0;
                }
            }
            b'\r' => {
                self.x = 0;
                self.pending_wrap = false;
            }
            0x0e => self.active_charset = 1,
            0x0f => self.active_charset = 0,
            _ => {}
        }
    }

    fn csi_dispatch(&mut self, params: &Params, intermediates: &[u8], ignore: bool, action: char) {
        if ignore {
            return;
        }
        match intermediates {
            [] => self.csi(params, action),
            [b'?'] => self.private_csi(params, action),
            [b'>'] if action == 'c' => self.reply(b"\x1b[>1;100;0c"),
            [b' '] if action == 'q' => self.set_cursor_style(raw_param(params, 0)),
            [b'!'] if action == 'p' => self.soft_reset(),
            _ => {}
        }
    }

    fn esc_dispatch(&mut self, intermediates: &[u8], ignore: bool, byte: u8) {
        if ignore {
            return;
        }
        match (intermediates, byte) {
            ([], b'D') => self.line_feed(),
            ([], b'E') => {
                self.line_feed();
                self.x = 0;
            }
            ([], b'H') => self.tabs[self.x] = true,
            ([], b'M') => self.reverse_index(),
            ([], b'7') => self.save_cursor(),
            ([], b'8') => self.restore_cursor(),
            ([], b'=') => self.modes.application_keypad = true,
            ([], b'>') => self.modes.application_keypad = false,
            ([], b'c') => self.full_reset(),
            ([b'#'], b'8') => {
                for row in &mut self.grid.rows {
                    row.reset(DEFAULT_COLOR);
                    row.cells.fill(Cell {
                        ch: 'E',
                        ..Cell::default()
                    });
                }
                self.full_damage = true;
            }
            ([b'('], b'0') => self.charsets[0] = Charset::LineDrawing,
            ([b'('], _) => self.charsets[0] = Charset::Ascii,
            ([b')'], b'0') => self.charsets[1] = Charset::LineDrawing,
            ([b')'], _) => self.charsets[1] = Charset::Ascii,
            _ => {}
        }
    }

    fn osc_dispatch(&mut self, params: &[&[u8]], _bell_terminated: bool) {
        self.osc(params);
    }
}
