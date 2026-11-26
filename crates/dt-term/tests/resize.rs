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
