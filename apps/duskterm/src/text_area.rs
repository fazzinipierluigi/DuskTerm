//! A multi-line text editor view, for the Config file page: typing, Enter, Backspace and
//! Delete, arrows, Home and End, Page Up and Page Down, Shift selection, the mouse, copy, cut,
//! paste and scrolling.
//!
//! Text is kept as one string per line, so an edit touches one line, and only the visible lines
//! are laid out: a file of a few hundred lines costs a screenful of rows per frame. Keys are read
//! as the single-line `TextField` reads them, from the keystroke's `key_char`.

use dt_core::theme::Theme;
use gpui::{
    ClipboardItem, Context, EventEmitter, FocusHandle, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Render, ScrollStrategy, Stateful,
    UniformListScrollHandle, Window, canvas, div, font, prelude::*, px, rgb, uniform_list,
};
use std::cell::Cell;
use std::ops::Range;
use std::rc::Rc;

pub(crate) enum TextAreaEvent {
    Changed,
    /// The cursor moved without an edit.
    Moved,
}

const LINE_HEIGHT: f32 = 18.0;
const FONT_SIZE: f32 = 12.0;
const PADDING: f32 = 8.0;
/// Lines one Page Up or Page Down moves by.
const PAGE_LINES: usize = 24;

/// A place in the text: a line and a byte index on a character boundary of it.
#[derive(Clone, Copy, Debug, Default, Eq, Ord, PartialEq, PartialOrd)]
pub(crate) struct Pos {
    pub(crate) line: usize,
    pub(crate) col: usize,
}

/// The text and its cursor, without any view: every edit the keys make.
#[derive(Debug)]
pub(crate) struct Buffer {
    lines: Vec<String>,
    pub(crate) cursor: Pos,
    /// The other end of the selection, while there is one.
    anchor: Option<Pos>,
    /// Column, in characters, that Up and Down keep across shorter lines.
    goal: Option<usize>,
}

/// The text with every line break as `\n`, as the editor holds it.
pub(crate) fn normalize_newlines(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\r', "\n")
}

/// Editor text with the line breaks of the file it came from: `\r\n` when that file used them.
pub(crate) fn with_line_ending(text: &str, crlf: bool) -> String {
    if crlf {
        text.replace('\n', "\r\n")
    } else {
        text.to_owned()
    }
}

/// The text a file read should put in the editor, or `None` to keep the editor as it is: edits
/// not saved yet stay, and a file that did not change is not set again. `loaded` is the last
/// file text read, normalized; line endings never count as an edit.
pub(crate) fn refreshed_text(editor: &str, loaded: &str, file: &str) -> Option<String> {
    let file = normalize_newlines(file);
    (editor == loaded && file != loaded).then_some(file)
}

/// How to scroll so the cursor line shows: up to it when it is above the first fully visible
/// line, down to it when it is below the last, else not at all.
fn scroll_for(first: usize, last: usize, line: usize) -> Option<ScrollStrategy> {
    if line < first {
        Some(ScrollStrategy::Top)
    } else if line > last {
        Some(ScrollStrategy::Bottom)
    } else {
        None
    }
}

/// The first and the last fully visible line, from the scroll offset and the view height.
#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "non-negative line counts"
)]
fn visible_lines(offset: f32, height: f32) -> (usize, usize) {
    let top = (-offset).max(0.0);
    let first = (top / LINE_HEIGHT).ceil() as usize;
    let last = ((top + height) / LINE_HEIGHT).floor() as usize;
    (first, last.saturating_sub(1).max(first))
}

fn split_lines(text: &str) -> Vec<String> {
    normalize_newlines(text)
        .split('\n')
        .map(str::to_owned)
        .collect()
}

fn byte_of_char(line: &str, chars: usize) -> usize {
    line.char_indices()
        .nth(chars)
        .map_or(line.len(), |(at, _)| at)
}

impl Buffer {
    pub(crate) fn new(text: &str) -> Self {
        Self {
            lines: split_lines(text),
            cursor: Pos::default(),
            anchor: None,
            goal: None,
        }
    }

    pub(crate) fn text(&self) -> String {
        self.lines.join("\n")
    }

    /// Replaces the text, keeping the cursor where it was when the text still reaches it.
    fn set_text(&mut self, text: &str) {
        self.lines = split_lines(text);
        self.anchor = None;
        self.goal = None;
        self.cursor = self.clamp(self.cursor);
    }

    fn clamp(&self, pos: Pos) -> Pos {
        let line = pos.line.min(self.lines.len() - 1);
        let text = &self.lines[line];
        let mut col = pos.col.min(text.len());
        while !text.is_char_boundary(col) {
            col -= 1;
        }
        Pos { line, col }
    }

    /// The selection, start first, when it is not empty.
    fn selection(&self) -> Option<(Pos, Pos)> {
        let anchor = self.anchor?;
        (anchor != self.cursor).then(|| (anchor.min(self.cursor), anchor.max(self.cursor)))
    }

    fn selected_text(&self) -> Option<String> {
        let (start, end) = self.selection()?;
        if start.line == end.line {
            return Some(self.lines[start.line][start.col..end.col].to_owned());
        }
        let mut text = self.lines[start.line][start.col..].to_owned();
        for line in &self.lines[start.line + 1..end.line] {
            text.push('\n');
            text.push_str(line);
        }
        text.push('\n');
        text.push_str(&self.lines[end.line][..end.col]);
        Some(text)
    }

    fn delete_selection(&mut self) -> bool {
        let Some((start, end)) = self.selection() else {
            self.anchor = None;
            return false;
        };
        if start.line == end.line {
            self.lines[start.line].replace_range(start.col..end.col, "");
        } else {
            let tail = self.lines[end.line][end.col..].to_owned();
            self.lines[start.line].truncate(start.col);
            self.lines[start.line].push_str(&tail);
            self.lines.drain(start.line + 1..=end.line);
        }
        self.cursor = start;
        self.anchor = None;
        true
    }

    /// Types or pastes text at the cursor, over the selection. Line breaks split the line.
    pub(crate) fn insert(&mut self, text: &str) {
        self.delete_selection();
        self.goal = None;
        let clean: String = text
            .replace("\r\n", "\n")
            .chars()
            .map(|c| if c == '\r' { '\n' } else { c })
            .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
            .collect();
        let Pos { line, col } = self.cursor;
        let tail = self.lines[line].split_off(col);
        let mut parts = clean.split('\n');
        if let Some(first) = parts.next() {
            self.lines[line].push_str(first);
        }
        let mut at = line;
        for part in parts {
            at += 1;
            self.lines.insert(at, part.to_owned());
        }
        self.cursor = Pos {
            line: at,
            col: self.lines[at].len(),
        };
        self.lines[at].push_str(&tail);
    }

    pub(crate) fn backspace(&mut self) {
        self.goal = None;
        if self.delete_selection() {
            return;
        }
        let Pos { line, col } = self.cursor;
        if col > 0 {
            let start = self.lines[line][..col]
                .char_indices()
                .next_back()
                .map_or(0, |(at, _)| at);
            self.lines[line].replace_range(start..col, "");
            self.cursor.col = start;
        } else if line > 0 {
            let text = self.lines.remove(line);
            let previous = &mut self.lines[line - 1];
            self.cursor = Pos {
                line: line - 1,
                col: previous.len(),
            };
            previous.push_str(&text);
        }
    }

    fn delete(&mut self) {
        self.goal = None;
        if self.delete_selection() {
            return;
        }
        let Pos { line, col } = self.cursor;
        if let Some(c) = self.lines[line][col..].chars().next() {
            self.lines[line].replace_range(col..col + c.len_utf8(), "");
        } else if line + 1 < self.lines.len() {
            let next = self.lines.remove(line + 1);
            self.lines[line].push_str(&next);
        }
    }

    /// Moves the cursor; with `select` the selection grows from where it was.
    fn move_to(&mut self, pos: Pos, select: bool) {
        if select {
            self.anchor.get_or_insert(self.cursor);
        } else {
            self.anchor = None;
        }
        self.cursor = self.clamp(pos);
    }

    fn left(&self) -> Pos {
        let Pos { line, col } = self.cursor;
        if col > 0 {
            let col = self.lines[line][..col]
                .char_indices()
                .next_back()
                .map_or(0, |(at, _)| at);
            Pos { line, col }
        } else if line > 0 {
            Pos {
                line: line - 1,
                col: self.lines[line - 1].len(),
            }
        } else {
            self.cursor
        }
    }

    fn right(&self) -> Pos {
        let Pos { line, col } = self.cursor;
        if let Some(c) = self.lines[line][col..].chars().next() {
            Pos {
                line,
                col: col + c.len_utf8(),
            }
        } else if line + 1 < self.lines.len() {
            Pos {
                line: line + 1,
                col: 0,
            }
        } else {
            self.cursor
        }
    }

    /// The cursor moved `lines` up (negative) or down, keeping its column.
    fn vertical(&mut self, lines: isize) -> Pos {
        let Pos { line, col } = self.cursor;
        let goal = *self
            .goal
            .get_or_insert_with(|| self.lines[line][..col].chars().count());
        let last = self.lines.len() - 1;
        // Moving past the first or the last line goes to the start or the end of the text.
        let Some(target) = line.checked_add_signed(lines) else {
            return Pos::default();
        };
        if target > last {
            return Pos {
                line: last,
                col: self.lines[last].len(),
            };
        }
        Pos {
            line: target,
            col: byte_of_char(&self.lines[target], goal),
        }
    }

    fn select_all(&mut self) {
        self.anchor = Some(Pos::default());
        let line = self.lines.len() - 1;
        self.cursor = Pos {
            line,
            col: self.lines[line].len(),
        };
    }
}

pub(crate) struct TextArea {
    buffer: Buffer,
    read_only: bool,
    focus: FocusHandle,
    theme: Theme,
    scroll: UniformListScrollHandle,
    /// Left edge of the text and the width of one character, measured while painting, to turn
    /// a click into a column.
    text_left: Rc<Cell<Pixels>>,
    char_width: Pixels,
    dragging: bool,
}

impl EventEmitter<TextAreaEvent> for TextArea {}

impl TextArea {
    pub(crate) fn new(text: &str, theme: Theme, cx: &mut Context<Self>) -> Self {
        Self {
            buffer: Buffer::new(text),
            read_only: false,
            focus: cx.focus_handle(),
            theme,
            scroll: UniformListScrollHandle::new(),
            text_left: Rc::new(Cell::new(Pixels::ZERO)),
            char_width: px(FONT_SIZE * 0.6),
            dragging: false,
        }
    }

    /// A view that selects and copies but never edits, as Tabby's read-only Defaults.
    pub(crate) fn read_only(mut self) -> Self {
        self.read_only = true;
        self
    }

    pub(crate) fn text(&self) -> String {
        self.buffer.text()
    }

    /// Replaces the text without reporting a change: the owner set it.
    pub(crate) fn set_text(&mut self, text: &str, cx: &mut Context<Self>) {
        self.buffer.set_text(text);
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: Theme) {
        self.theme = theme;
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The first and the last fully visible line, as last painted.
    pub(crate) fn visible(&self) -> (usize, usize) {
        let state = self.scroll.0.borrow();
        let handle = &state.base_handle;
        visible_lines(
            f32::from(handle.offset().y),
            f32::from(handle.bounds().size.height),
        )
    }

    pub(crate) fn cursor_line(&self) -> usize {
        self.buffer.cursor.line
    }

    /// Scrolls only when the cursor left the view, by as little as shows it.
    fn reveal_cursor(&self) {
        let (first, last) = self.visible();
        let line = self.buffer.cursor.line;
        if let Some(strategy) = scroll_for(first, last, line) {
            self.scroll.scroll_to_item_strict(line, strategy);
        }
    }

    fn edit(&mut self, edit: impl FnOnce(&mut Buffer), cx: &mut Context<Self>) {
        if self.read_only {
            return;
        }
        edit(&mut self.buffer);
        cx.emit(TextAreaEvent::Changed);
    }

    #[allow(clippy::cast_possible_wrap, reason = "a page is a few dozen lines")]
    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        let held = keystroke.modifiers;
        let command = held.control || held.platform;
        let shift = held.shift;
        let buffer = &mut self.buffer;
        match keystroke.key.as_str() {
            "left" => buffer.move_to(buffer.left(), shift),
            "right" => buffer.move_to(buffer.right(), shift),
            "up" => {
                let pos = buffer.vertical(-1);
                buffer.move_to(pos, shift);
            }
            "down" => {
                let pos = buffer.vertical(1);
                buffer.move_to(pos, shift);
            }
            "pageup" => {
                let pos = buffer.vertical(-(PAGE_LINES as isize));
                buffer.move_to(pos, shift);
            }
            "pagedown" => {
                let pos = buffer.vertical(PAGE_LINES as isize);
                buffer.move_to(pos, shift);
            }
            "home" => {
                let line = if command { 0 } else { buffer.cursor.line };
                buffer.move_to(Pos { line, col: 0 }, shift);
            }
            "end" => {
                let line = if command {
                    buffer.lines.len() - 1
                } else {
                    buffer.cursor.line
                };
                buffer.move_to(
                    Pos {
                        line,
                        col: buffer.lines[line].len(),
                    },
                    shift,
                );
            }
            "a" if command => buffer.select_all(),
            "c" if command => {
                if let Some(text) = buffer.selected_text() {
                    cx.write_to_clipboard(ClipboardItem::new_string(text));
                }
            }
            "x" if command => {
                if let Some(text) = buffer.selected_text() {
                    if !self.read_only {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                    }
                    self.edit(|buffer| buffer.insert(""), cx);
                }
            }
            "v" if command => {
                if let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) {
                    self.edit(|buffer| buffer.insert(&text), cx);
                }
            }
            "enter" if !command => self.edit(|buffer| buffer.insert("\n"), cx),
            "backspace" => self.edit(Buffer::backspace, cx),
            "delete" => self.edit(Buffer::delete, cx),
            // Tab and Escape leave the field, as in Tabby's textarea; shortcuts go to the page.
            "tab" | "escape" => return,
            _ => {
                if command || held.alt {
                    return;
                }
                let Some(text) = keystroke.key_char.clone() else {
                    return;
                };
                self.edit(|buffer| buffer.insert(&text), cx);
            }
        }
        self.reveal_cursor();
        cx.emit(TextAreaEvent::Moved);
        cx.stop_propagation();
        cx.notify();
    }

    /// The place a click at `x` on line `line` points to.
    fn hit(&self, line: usize, x: Pixels) -> Pos {
        let offset = (x - self.text_left.get()).max(Pixels::ZERO);
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "a non-negative column"
        )]
        let chars = (offset / self.char_width).round() as usize;
        let line = line.min(self.buffer.lines.len() - 1);
        Pos {
            line,
            col: byte_of_char(&self.buffer.lines[line], chars),
        }
    }

    fn row(&self, ix: usize, focused: bool, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let theme = self.theme;
        let text = &self.buffer.lines[ix];
        let selection = self.buffer.selection().and_then(|(start, end)| {
            (start.line <= ix && ix <= end.line).then(|| {
                let from = if ix == start.line { start.col } else { 0 };
                let to = if ix == end.line { end.col } else { text.len() };
                (from, to, ix < end.line)
            })
        });
        let caret = (focused && self.buffer.cursor.line == ix).then_some(self.buffer.cursor.col);
        let mut cuts = vec![0, text.len()];
        if let Some((from, to, _)) = selection {
            cuts.extend([from, to]);
        }
        cuts.extend(caret);
        cuts.sort_unstable();
        cuts.dedup();
        let caret_element = || {
            div().relative().w(px(0.0)).h(px(LINE_HEIGHT)).child(
                div()
                    .absolute()
                    .top(px(2.0))
                    .w(px(1.5))
                    .h(px(LINE_HEIGHT - 4.0))
                    .bg(rgb(theme.foreground)),
            )
        };
        let mut row = div()
            .id(("text-area-line", ix))
            .h(px(LINE_HEIGHT))
            .px(px(PADDING))
            .flex()
            .items_center()
            .whitespace_nowrap();
        for pair in cuts.windows(2) {
            let (from, to) = (pair[0], pair[1]);
            if caret == Some(from) {
                row = row.child(caret_element());
            }
            let selected = selection.is_some_and(|(start, end, _)| start <= from && to <= end);
            row = row.child(
                div()
                    .when(selected, |piece| {
                        piece
                            .bg(rgb(theme.selection_bg))
                            .text_color(rgb(theme.selection_fg))
                    })
                    .child(text[from..to].replace('\t', "    ")),
            );
        }
        if caret == Some(text.len()) {
            row = row.child(caret_element());
        }
        if selection.is_some_and(|(_, _, past_end)| past_end) {
            row = row.child(
                div()
                    .w(self.char_width)
                    .h(px(LINE_HEIGHT))
                    .bg(rgb(theme.selection_bg)),
            );
        }
        row.on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, event: &MouseDownEvent, window, cx| {
                window.focus(&this.focus);
                let pos = this.hit(ix, event.position.x);
                this.buffer.goal = None;
                this.buffer.move_to(pos, event.modifiers.shift);
                this.dragging = true;
                cx.notify();
            }),
        )
        .on_mouse_move(cx.listener(move |this, event: &MouseMoveEvent, _, cx| {
            if this.dragging && event.pressed_button == Some(MouseButton::Left) {
                let pos = this.hit(ix, event.position.x);
                this.buffer.move_to(pos, true);
                cx.notify();
            }
        }))
    }

    fn rows(
        &mut self,
        range: Range<usize>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Vec<Stateful<gpui::Div>> {
        let focused = self.focus.is_focused(window);
        range
            .filter(|ix| *ix < self.buffer.lines.len())
            .map(|ix| self.row(ix, focused, cx))
            .collect()
    }
}

impl Render for TextArea {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let text_font = font(dt_render::FONT_FAMILY);
        let system = window.text_system();
        if let Ok(size) = system.advance(system.resolve_font(&text_font), px(FONT_SIZE), 'm') {
            self.char_width = size.width;
        }
        let focused = self.focus.is_focused(window);
        let left = self.text_left.clone();
        let border = Hsla::from(rgb(if focused { theme.accent } else { theme.muted }))
            .opacity(if focused { 1.0 } else { 0.4 });
        div()
            .id("text-area")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.dragging = false),
            )
            .relative()
            .size_full()
            .py(px(4.0))
            .rounded(px(3.0))
            .border_1()
            .border_color(border)
            .bg(rgb(theme.background))
            .text_color(rgb(theme.foreground))
            .font(text_font)
            .text_size(px(FONT_SIZE))
            .line_height(px(LINE_HEIGHT))
            .cursor_text()
            .child(
                canvas(
                    move |bounds, _, _| left.set(bounds.origin.x + px(PADDING)),
                    |_, (), _, _| {},
                )
                .absolute()
                .size_full(),
            )
            .child(
                uniform_list(
                    "text-area-lines",
                    self.buffer.lines.len(),
                    cx.processor(Self::rows),
                )
                .track_scroll(self.scroll.clone())
                .size_full(),
            )
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::{
        Buffer, Pos, ScrollStrategy, normalize_newlines, refreshed_text, scroll_for, visible_lines,
        with_line_ending,
    };

    #[test]
    fn enter_splits_line() {
        let mut buffer = Buffer::new("version = 1");
        buffer.cursor = Pos { line: 0, col: 7 };
        buffer.insert("\n");
        assert_eq!(buffer.text(), "version\n = 1");
        assert_eq!(buffer.cursor, Pos { line: 1, col: 0 });
    }

    #[test]
    fn backspace_joins_lines() {
        let mut buffer = Buffer::new("a = 1\nb = 2");
        buffer.cursor = Pos { line: 1, col: 0 };
        buffer.backspace();
        assert_eq!(buffer.text(), "a = 1b = 2");
        assert_eq!(buffer.cursor, Pos { line: 0, col: 5 });
    }

    #[test]
    fn paste_multiline_moves_cursor_to_end() {
        let mut buffer = Buffer::new("[x]\n");
        buffer.cursor = Pos { line: 1, col: 0 };
        buffer.insert("a = 1\r\nb = \"é\"");
        assert_eq!(buffer.text(), "[x]\na = 1\nb = \"é\"");
        assert_eq!(
            buffer.cursor,
            Pos {
                line: 2,
                col: "b = \"é\"".len()
            }
        );
    }

    #[test]
    fn selection_is_replaced_and_copied_across_lines() {
        let mut buffer = Buffer::new("one\ntwo\nthree");
        buffer.cursor = Pos { line: 0, col: 1 };
        buffer.move_to(Pos { line: 2, col: 2 }, true);
        assert_eq!(buffer.selected_text().as_deref(), Some("ne\ntwo\nth"));
        buffer.insert("X");
        assert_eq!(buffer.text(), "oXree");
        assert_eq!(buffer.cursor, Pos { line: 0, col: 2 });
    }

    #[test]
    fn up_and_down_keep_the_column() {
        let mut buffer = Buffer::new("abcdef\nab\nabcdef");
        buffer.cursor = Pos { line: 0, col: 5 };
        let down = buffer.vertical(1);
        buffer.move_to(down, false);
        assert_eq!(buffer.cursor, Pos { line: 1, col: 2 });
        let down = buffer.vertical(1);
        buffer.move_to(down, false);
        assert_eq!(buffer.cursor, Pos { line: 2, col: 5 });
        assert_eq!(buffer.vertical(-30), Pos { line: 0, col: 0 });
    }

    #[test]
    fn scrolls_only_when_the_cursor_leaves_the_view() {
        assert_eq!(scroll_for(10, 35, 10), None);
        assert_eq!(scroll_for(10, 35, 20), None);
        assert_eq!(scroll_for(10, 35, 35), None);
        assert!(matches!(scroll_for(10, 35, 9), Some(ScrollStrategy::Top)));
        assert!(matches!(
            scroll_for(10, 35, 36),
            Some(ScrollStrategy::Bottom)
        ));
        // 460 px of 18 px lines: 25 whole lines; a half-scrolled first line is not visible.
        assert_eq!(visible_lines(0.0, 460.0), (0, 24));
        assert_eq!(visible_lines(-9.0, 460.0), (1, 25));
        assert_eq!(visible_lines(-180.0, 460.0), (10, 34));
    }

    #[test]
    fn crlf_files_compare_by_their_text() {
        let file = "version = 1\r\n# mine\r\n";
        assert_eq!(normalize_newlines(file), "version = 1\n# mine\n");
        // Read once, the same file again is no change, and no edit either.
        let loaded = refreshed_text("", "", file).unwrap();
        assert_eq!(refreshed_text(&loaded, &loaded, file), None);
        // Changed outside while the editor holds the file: the editor follows.
        let outside = "version = 1\r\n# theirs\r\n";
        assert_eq!(
            refreshed_text(&loaded, &loaded, outside).as_deref(),
            Some("version = 1\n# theirs\n")
        );
        // Edited in the editor: the edits stay.
        assert_eq!(refreshed_text("version = 2\n", &loaded, outside), None);
        // Saved back with the file's own line endings.
        assert_eq!(with_line_ending(&loaded, true), file);
        assert_eq!(with_line_ending(&loaded, false), loaded);
    }

    #[test]
    fn delete_at_line_end_joins_the_next() {
        let mut buffer = Buffer::new("a\nb");
        buffer.cursor = Pos { line: 0, col: 1 };
        buffer.delete();
        assert_eq!(buffer.text(), "ab");
        buffer.set_text("x");
        assert_eq!(buffer.cursor, Pos { line: 0, col: 1 });
    }
}
