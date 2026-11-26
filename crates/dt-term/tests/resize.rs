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

fn fill(t: &mut Terminal, lines: usize) {
    for n in 0..lines {
        t.feed(format!("line{n:02}-xxxxxxxxxxxxxxxxxxxx\r\n").as_bytes());
    }
    t.feed(b"$ ");
}

#[test]
fn growing_rows_at_the_bottom_pulls_scrollback_back() {
    let mut t = term(40, 10, 100);
    fill(&mut t, 30);
    let before = screen(&t);
    t.resize(40, 5);
    t.resize(40, 10);
    assert_eq!(screen(&t), before);
    assert_eq!(cursor(&t), (2, 9));
    assert_eq!(t.history_len(), 21);
}

#[test]
fn growing_columns_at_the_bottom_pulls_scrollback_back() {
    let mut t = term(40, 6, 100);
    fill(&mut t, 30);
    let before = screen(&t);
    t.resize(20, 6);
    t.resize(40, 6);
    assert_eq!(screen(&t), before);
    assert_eq!(cursor(&t), (2, 5));
}

#[test]
fn growing_rows_with_room_below_keeps_the_top() {
    // After `clear` the prompt sits at the top: growing adds blank rows below it.
    let mut t = term(40, 5, 100);
    fill(&mut t, 10);
    t.feed(b"\x1b[H\x1b[2J$ ");
    t.resize(40, 10);
    assert_eq!(cursor(&t), (2, 0));
    assert_eq!(screen(&t)[0], "$");
}

#[test]
fn round_trip_keeps_hard_and_soft_lines() {
    let mut t = term(40, 10, 100);
    let long = "A".repeat(60);
    t.feed(format!("{long}\r\nshort\r\n{}\r\n$ ", "B".repeat(35)).as_bytes());
    let lines = t.logical_lines();
    let before = screen(&t);
    t.resize(20, 10);
    t.resize(13, 3);
    t.resize(40, 10);
    assert_eq!(t.logical_lines(), lines);
    assert_eq!(screen(&t), before);
    assert_eq!(cursor(&t), (2, 4));
}

#[test]
fn alt_screen_is_not_reflowed_and_primary_comes_back() {
    let mut t = term(20, 5, 100);
    t.feed(b"primary aaaaaaaaaaaaaaaa\r\nsecond\r\n$ vim");
    let lines = t.logical_lines();
    t.feed(b"\x1b[?1049h\x1b[H\x1b[2Jalt-row-0123456789\x1b[5;1Hstatus");
    t.resize(10, 3);
    assert_eq!(screen(&t), ["alt-row-01", "", ""]);
    t.feed(b"\x1b[H\x1b[2Jredrawn\x1b[3;1Hstatus");
    t.resize(20, 5);
    assert_eq!(screen(&t)[0], "redrawn");
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.logical_lines(), lines);
    assert_eq!(cursor(&t), (5, 3));
}

#[test]
fn tiny_sizes_and_back_keep_content() {
    // Scrollback is capped in rows, so it must hold the lines at one column.
    let mut t = term(40, 6, 1000);
    fill(&mut t, 10);
    let lines = t.logical_lines();
    for (cols, rows) in [(1, 1), (2, 1), (1, 3), (3, 2), (40, 6)] {
        t.resize(cols, rows);
    }
    // The cursor line is truncated like xterm.js does; the shell redraws it.
    assert_eq!(t.logical_lines()[..10], lines[..10]);
    assert_eq!(t.display_text(4), "line09-xxxxxxxxxxxxxxxxxxxx");
    assert_eq!(cursor(&t).1, 5);
}

#[test]
fn resize_storm_lands_on_the_last_size() {
    let mut t = term(80, 24, 1000);
    fill(&mut t, 200);
    let lines = t.logical_lines();
    for step in 0..60u16 {
        t.resize(40 + step % 50, 10 + step % 20);
    }
    t.resize(80, 24);
    assert_eq!(t.size(), (80, 24));
    assert_eq!(t.logical_lines(), lines);
    assert_eq!(cursor(&t), (2, 23));
}

#[test]
fn scrolled_view_stays_on_the_same_content() {
    let mut t = term(40, 5, 100);
    fill(&mut t, 30);
    t.scroll_by(10);
    let top = t.display_text(0);
    assert!(top.starts_with("line16"), "{top}");
    t.resize(20, 5);
    assert!(t.scroll_offset() > 0);
    assert_eq!(t.display_text(0), top[..20]);
    t.resize(40, 8);
    assert_eq!(t.display_text(0), top);
}

#[test]
fn view_at_the_bottom_stays_at_the_bottom() {
    let mut t = term(40, 5, 100);
    fill(&mut t, 30);
    t.resize(20, 5);
    assert_eq!(t.scroll_offset(), 0);
}
