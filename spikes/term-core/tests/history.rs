use term_core::{BOLD, DEFAULT_COLOR, Terminal, indexed};

fn scroll_out(term: &mut Terminal, rows: usize) {
    for _ in 0..rows {
        term.feed(b"\r\n");
    }
}

#[test]
fn compaction_round_trips_styles() {
    let mut term = Terminal::new(20, 3, 100);
    term.feed(b"\x1b[31;1mred\x1b[0m plain\r\n");
    scroll_out(&mut term, 4);
    let row = term.history_row(0);
    assert_eq!(term.history_text(0), "red plain");
    assert_eq!(row[0].style.fg, indexed(1));
    assert_eq!(row[2].style.flags & BOLD, BOLD);
    assert_eq!(row[3].style.fg, DEFAULT_COLOR);
    assert_eq!(row[4].style.flags & BOLD, 0);
}

#[test]
fn wide_char_at_wrap_survives() {
    let mut term = Terminal::new(5, 2, 100);
    term.feed("abcd界e\r\n".as_bytes());
    scroll_out(&mut term, 3);
    assert_eq!(term.history_text(0), "abcd");
    assert!(term.history_wrapped(0));
    assert_eq!(term.history_text(1), "界e");
    let row = term.history_row(1);
    assert!(row[0].wide);
    assert!(row[1].spacer);
    assert_eq!(row[2].text(), "e");
}

#[test]
fn combining_marks_survive() {
    let mut term = Terminal::new(10, 2, 100);
    term.feed("e\u{301}x\r\n".as_bytes());
    scroll_out(&mut term, 3);
    assert_eq!(term.history_text(0), "e\u{301}x");
    assert_eq!(term.history_row(0)[0].text(), "e\u{301}");
}

#[test]
fn resize_full_history_preserves_text_order() {
    let mut term = Terminal::new(10, 3, 100);
    for n in 0..120 {
        term.feed(format!("line-{n:04}-abcdefgh\r\n").as_bytes());
    }
    let before = term.logical_lines();
    let complete = &before[1..];
    term.resize(7, 3);
    let narrow = term.logical_lines();
    assert!(narrow.len() >= 2);
    let tail = &narrow[1..];
    assert!(complete.ends_with(tail), "narrow resize changed text order");
    term.resize(40, 3);
    let wide = term.logical_lines();
    assert_eq!(&wide[1..], tail, "widening lost or reordered lines");
}

#[test]
fn history_limit_evicts_oldest() {
    let mut term = Terminal::new(10, 2, 5);
    for n in 0..20 {
        term.feed(format!("{n}\r\n").as_bytes());
    }
    assert_eq!(term.history_len(), 5);
    assert_eq!(term.history_text(0), "14");
    assert_eq!(term.history_text(4), "18");
}

#[test]
fn real_space_before_wrapped_wide_char_survives() {
    let mut term = Terminal::new(5, 3, 100);
    term.feed("abcd 界x\r\n".as_bytes());
    assert_eq!(term.logical_lines(), vec!["abcd 界x"]);
    term.resize(20, 3);
    assert_eq!(term.logical_lines(), vec!["abcd 界x"]);
}

#[test]
fn wide_pad_is_removed_on_reflow() {
    let mut term = Terminal::new(5, 3, 100);
    term.feed("abcd界x\r\n".as_bytes());
    assert_eq!(term.logical_lines(), vec!["abcd界x"]);
    term.resize(20, 3);
    assert_eq!(term.logical_lines(), vec!["abcd界x"]);
}

#[test]
fn erase_through_wide_char_clears_both_halves() {
    let mut term = Terminal::new(10, 2, 10);
    term.feed("a界b\x1b[1;3H\x1b[K".as_bytes());
    let row = term.visible_row(0);
    assert!(row.iter().all(|cell| !cell.wide && !cell.spacer));
    assert_eq!(row[0].text(), "a");
}

#[test]
fn resize_with_history_room_keeps_every_line() {
    let mut term = Terminal::new(10, 3, 1000);
    for n in 0..60 {
        term.feed(format!("line-{n:04}-abcdefgh\r\n").as_bytes());
    }
    let before = term.logical_lines();
    term.resize(7, 3);
    assert_eq!(term.logical_lines(), before);
    term.resize(40, 3);
    assert_eq!(term.logical_lines(), before);
}
