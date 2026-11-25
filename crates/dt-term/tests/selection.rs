//! Selection and text extraction.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_term::{Selection, SelectionKind, Terminal, TerminalConfig};

fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(TerminalConfig {
        cols,
        rows,
        scrollback: 100,
    })
}

fn select(t: &Terminal, from: (u16, u16), to: (u16, u16), kind: SelectionKind) -> String {
    let mut selection = Selection::start(t.point_at(from.0, from.1), kind);
    selection.update(t.point_at(to.0, to.1));
    t.selection_text(&selection)
}

#[test]
fn selection_spans_wrapped_lines_without_newline() {
    let mut t = term(5, 3);
    t.feed(b"abcdefgh\r\nnext");
    assert_eq!(
        select(&t, (1, 0), (2, 2), SelectionKind::Cell),
        "bcdefgh\nnex"
    );
}

#[test]
fn selection_keeps_wide_chars_once() {
    let mut t = term(10, 2);
    t.feed("a界e\u{301}b".as_bytes());
    assert_eq!(
        select(&t, (0, 0), (4, 0), SelectionKind::Cell),
        "a界e\u{301}b"
    );
    assert_eq!(select(&t, (2, 0), (2, 0), SelectionKind::Cell), "界");
}

#[test]
fn word_and_line_selection() {
    let mut t = term(30, 2);
    t.feed(b"hello big_world/x again");
    assert_eq!(
        select(&t, (8, 0), (8, 0), SelectionKind::Word),
        "big_world/x"
    );
    assert_eq!(
        select(&t, (3, 0), (3, 0), SelectionKind::Line),
        "hello big_world/x again"
    );
}

#[test]
fn block_selection() {
    let mut t = term(10, 3);
    t.feed(b"abcdef\r\nghijkl\r\nmnopqr");
    assert_eq!(
        select(&t, (1, 0), (2, 2), SelectionKind::Block),
        "bc\nhi\nno"
    );
}

#[test]
fn selection_survives_scrolling() {
    let mut t = term(10, 2);
    t.feed(b"target\r\nx");
    let mut selection = Selection::start(t.point_at(0, 0), SelectionKind::Cell);
    selection.update(t.point_at(5, 0));
    t.feed(b"\r\n1\r\n2\r\n3");
    assert_eq!(t.selection_text(&selection), "target");
    let range = t.selection_range(&selection).unwrap();
    t.scroll_by(isize::MAX);
    assert!(range.contains(t.point_at(0, 0)));
}

#[test]
fn word_separators_follow_the_setting() {
    let mut t = term(40, 2);
    t.feed(b"user@host:/var/log");
    // The built-in set keeps the whole address as one word.
    assert_eq!(
        select(&t, (3, 0), (3, 0), SelectionKind::Word),
        "user@host:/var/log"
    );
    // Tabby's wordSeparator with "@:/" splits it.
    t.set_word_separators(" ()[]{}'\"@:/");
    assert_eq!(select(&t, (3, 0), (3, 0), SelectionKind::Word), "user");
    assert_eq!(select(&t, (6, 0), (6, 0), SelectionKind::Word), "host");
}
