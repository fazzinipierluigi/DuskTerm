//! Resize behaviour, compared with xterm.js (Tabby).
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]

use dt_term::{Terminal, TerminalConfig};

fn term(cols: u16, rows: u16, scrollback: usize) -> Terminal {
    Terminal::new(TerminalConfig {
        cols,
        rows,
        scrollback,
    })
}

fn screen(t: &Terminal) -> Vec<String> {
    (0..t.size().1).map(|y| t.display_text(y)).collect()
}

fn cursor(t: &Terminal) -> (u16, u16) {
    let cursor = t.cursor();
    (cursor.x, cursor.y)
}

#[test]
fn erase_from_column_zero_breaks_the_wrap_link() {
    // zsh redraws its prompt over the continuation row of a wrapped line with `\r ESC[J`.
    let mut t = term(10, 4, 100);
    t.feed(b"aaaaaaaaaabbb\r\x1b[Jnew\r\n$ ");
    assert_eq!(t.logical_lines(), ["aaaaaaaaaa", "new", "$"]);
    t.resize(20, 4);
    assert_eq!(screen(&t)[..2], ["aaaaaaaaaa", "new"]);
}

#[test]
fn erase_line_from_column_zero_breaks_the_wrap_link() {
    let mut t = term(10, 4, 100);
    t.feed(b"aaaaaaaaaabbb\r\x1b[Knew\r\n$ ");
    assert_eq!(t.logical_lines(), ["aaaaaaaaaa", "new", "$"]);
}

#[test]
fn erase_after_column_zero_keeps_the_wrap_link() {
    let mut t = term(10, 4, 100);
    t.feed(b"aaaaaaaaaabbb\x1b[K\r\n$ ");
    assert_eq!(t.logical_lines(), ["aaaaaaaaaabbb", "$"]);
}

#[test]
fn cursor_line_is_not_rewrapped_when_shrinking() {
    // Like xterm.js: the shell redraws its edit line from the old layout, so the rows that
    // hold the cursor keep their place instead of wrapping.
    let mut t = term(20, 4, 100);
    t.feed(b"out\r\n$ echo abcdefghijk");
    t.resize(10, 4);
    assert_eq!(screen(&t), ["out", "$ echo abc", "", ""]);
    assert_eq!(cursor(&t), (9, 1));
}

#[test]
fn cursor_line_is_not_joined_when_growing() {
    let mut t = term(10, 4, 100);
    t.feed(b"out\r\n$ echo abcdefghijk");
    assert_eq!(cursor(&t), (8, 2));
    t.resize(20, 4);
    assert_eq!(screen(&t), ["out", "$ echo abc", "defghijk", ""]);
    assert_eq!(cursor(&t), (8, 2));
}

#[test]
fn shell_redraw_after_growing_keeps_the_output_above() {
    // zsh moves up by the rows its edit line used before the resize, then clears and redraws.
    let mut t = term(10, 5, 100);
    t.feed(b"hello\r\n$ echo abcdefghijk");
    t.resize(20, 5);
    t.feed(b"\r\x1b[A\x1b[J$ echo abcdefghijk");
    assert_eq!(screen(&t)[..2], ["hello", "$ echo abcdefghijk"]);
}

#[test]
fn rows_outside_the_cursor_line_still_reflow() {
    let mut t = term(10, 4, 100);
    t.feed(b"aaaaaaaaaabbbbb\r\n$ ");
    t.resize(20, 4);
    assert_eq!(screen(&t), ["aaaaaaaaaabbbbb", "$", "", ""]);
}
