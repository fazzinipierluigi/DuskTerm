//! Terminal behavior, driven only through the byte stream.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::assert_is_empty,
    clippy::cast_possible_truncation
)]

use dt_term::{
    BOLD, DEFAULT_COLOR, INVERSE, MouseMode, TermEvent, Terminal, TerminalConfig, UNDERLINE,
    indexed, rgb,
};

fn term(cols: u16, rows: u16) -> Terminal {
    Terminal::new(TerminalConfig {
        cols,
        rows,
        scrollback: 100,
    })
}

fn feed(t: &mut Terminal, text: &str) {
    t.feed(text.as_bytes());
}

#[test]
fn prints_wraps_and_keeps_pending_wrap() {
    let mut t = term(5, 3);
    feed(&mut t, "abcde");
    assert_eq!((t.cursor().x, t.cursor().y), (4, 0));
    assert_eq!(t.line_text(1), "");
    feed(&mut t, "f");
    assert_eq!(t.line_text(0), "abcde");
    assert_eq!(t.line_text(1), "f");
    assert!(t.row_wrapped(0));
}

#[test]
fn wide_char_wraps_with_pad() {
    let mut t = term(5, 3);
    feed(&mut t, "abcd界");
    assert_eq!(t.line_text(0), "abcd");
    assert_eq!(t.line_text(1), "界");
    assert!(t.row(1)[0].is_wide());
    assert!(t.row(1)[1].is_spacer());
    assert!(t.row_wrapped(0));
    assert_eq!((t.cursor().x, t.cursor().y), (2, 1));
}

#[test]
fn combining_mark_joins_previous_cell() {
    let mut t = term(10, 2);
    feed(&mut t, "e\u{301}x");
    assert_eq!(t.cell_text(0, 0), "e\u{301}");
    assert_eq!(t.cell_text(1, 0), "x");
    assert_eq!(t.cursor().x, 2);
}

#[test]
fn sgr_16_256_truecolor() {
    let mut t = term(10, 2);
    feed(
        &mut t,
        "\x1b[31mA\x1b[38;5;200mB\x1b[38;2;1;2;3mC\x1b[48:2::4:5:6mD\x1b[1;4;7mE\x1b[0mF",
    );
    let row = t.row(0);
    assert_eq!(row[0].fg, indexed(1));
    assert_eq!(row[1].fg, indexed(200));
    assert_eq!(row[2].fg, rgb(1, 2, 3));
    assert_eq!(row[3].bg, rgb(4, 5, 6));
    assert_eq!(row[4].style_flags(), BOLD | UNDERLINE | INVERSE);
    assert_eq!(
        (row[5].fg, row[5].bg, row[5].style_flags()),
        (DEFAULT_COLOR, DEFAULT_COLOR, 0)
    );
}

#[test]
fn cursor_movement_clamps() {
    let mut t = term(10, 5);
    feed(&mut t, "\x1b[99;99H");
    assert_eq!((t.cursor().x, t.cursor().y), (9, 4));
    feed(&mut t, "\x1b[2;3H");
    assert_eq!((t.cursor().x, t.cursor().y), (2, 1));
    feed(&mut t, "\x1b[9A\x1b[9D");
    assert_eq!((t.cursor().x, t.cursor().y), (0, 0));
    feed(&mut t, "\x1b[2B\x1b[4C\x1b[G");
    assert_eq!((t.cursor().x, t.cursor().y), (0, 2));
}

#[test]
fn erase_splits_wide_char_safely() {
    let mut t = term(10, 2);
    feed(&mut t, "a界b\x1b[1;3H\x1b[K");
    assert!(
        t.row(0)
            .iter()
            .all(|cell| !cell.is_wide() && !cell.is_spacer())
    );
    assert_eq!(t.line_text(0), "a");
}

#[test]
fn scroll_region_scrolls_only_inside() {
    let mut t = term(5, 5);
    feed(&mut t, "0\r\n1\r\n2\r\n3\r\n4\x1b[2;4r\x1b[4;1H\n");
    let lines: Vec<_> = (0..5).map(|y| t.line_text(y)).collect();
    assert_eq!(lines, ["0", "2", "3", "", "4"]);
}

#[test]
fn insert_delete_lines_and_chars() {
    let mut t = term(6, 4);
    feed(&mut t, "abcdef\x1b[1;2H\x1b[2@");
    assert_eq!(t.line_text(0), "a  bcd");
    feed(&mut t, "\x1b[2P");
    assert_eq!(t.line_text(0), "abcd");
    feed(&mut t, "\x1b[2;1Hxx\x1b[3;1Hyy\x1b[2;1H\x1b[L");
    assert_eq!(
        (t.line_text(1).as_str(), t.line_text(2).as_str()),
        ("", "xx")
    );
    feed(&mut t, "\x1b[M");
    assert_eq!(t.line_text(1), "xx");
}

#[test]
fn alt_screen_restores_primary_and_cursor() {
    let mut t = term(10, 3);
    feed(&mut t, "primary\x1b[?1049h");
    assert!(t.is_alt_screen());
    assert_eq!(t.line_text(0), "");
    feed(&mut t, "alt\x1b[?1049l");
    assert!(!t.is_alt_screen());
    assert_eq!(t.line_text(0), "primary");
    assert_eq!(t.cursor().x, 7);
}

#[test]
fn decset_tracks_modes() {
    let mut t = term(10, 3);
    assert!(t.modes().autowrap && t.cursor().visible);
    feed(
        &mut t,
        "\x1b[?1h\x1b[?7l\x1b[?25l\x1b[?1002h\x1b[?1006h\x1b[?2004h\x1b[?1004h",
    );
    let modes = t.modes();
    assert!(modes.application_cursor && !modes.autowrap && modes.mouse_sgr);
    assert!(modes.bracketed_paste && modes.focus_reporting);
    assert_eq!(modes.mouse, MouseMode::Drag);
    assert!(!t.cursor().visible);
}

#[test]
fn dsr_and_da_replies() {
    let mut t = term(10, 5);
    feed(&mut t, "\x1b[5n");
    assert_eq!(t.take_replies(), b"\x1b[0n");
    feed(&mut t, "\x1b[2;3H\x1b[6n");
    assert_eq!(t.take_replies(), b"\x1b[2;3R");
    feed(&mut t, "\x1b[c");
    assert!(t.take_replies().starts_with(b"\x1b[?"));
    assert!(t.take_replies().is_empty());
}

#[test]
fn tabs_set_and_clear() {
    let mut t = term(20, 2);
    feed(&mut t, "\t");
    assert_eq!(t.cursor().x, 8);
    feed(&mut t, "\r\x1b[3g\x1b[5G\x1bH\r\t");
    assert_eq!(t.cursor().x, 4);
}

#[test]
fn dec_line_drawing_charset() {
    let mut t = term(10, 2);
    feed(&mut t, "\x1b(0qx\x1b(Bq");
    assert_eq!(t.line_text(0), "─│q");
}

#[test]
fn random_bytes_never_panic() {
    let mut t = term(40, 12);
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    for round in 0..200 {
        let mut chunk = Vec::with_capacity(4096);
        for _ in 0..4096 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            let byte = state as u8;
            chunk.push(if state & 0x300 == 0 { 0x1b } else { byte });
        }
        t.feed(&chunk);
        let (cols, rows) = t.size();
        assert!(t.cursor().x < cols && t.cursor().y < rows, "round {round}");
        let _ = t.take_replies();
        let _ = t.take_events();
    }
}

#[test]
fn huge_osc_is_bounded() {
    let mut t = term(10, 2);
    let mut data = b"\x1b]2;".to_vec();
    data.extend(std::iter::repeat_n(b'a', 8 * 1024 * 1024));
    data.extend_from_slice(b"\x07ok");
    t.feed(&data);
    assert!(t.osc_buffered_bytes() <= 16 * 1024);
    for event in t.take_events() {
        if let TermEvent::Title(title) = event {
            assert!(title.len() <= 4096);
        }
    }
    assert_eq!(t.line_text(0), "ok");
}

#[test]
fn double_escape_cannot_bypass_osc_cap() {
    let mut t = term(10, 2);
    let mut data = b"\x1b]0;x\x1b\x1b]0;".to_vec();
    data.extend(std::iter::repeat_n(b'A', 64 * 1024));
    t.feed(&data);
    assert_eq!(t.osc_buffered_bytes(), 8 * 1024);
}

#[test]
fn dsr_after_origin_restore_does_not_underflow() {
    let mut t = term(20, 24);
    feed(&mut t, "\x1b[?6h\x1b[5;10r\x1b7\x1b[12;20r\x1b8\x1b[6n");
    let reply = String::from_utf8(t.take_replies()).unwrap();
    assert!(reply.len() < 12, "{reply:?}");
}

#[test]
fn del_is_not_printed() {
    let mut t = term(10, 2);
    feed(&mut t, "a\x7fb");
    assert_eq!(t.line_text(0), "ab");
    assert_eq!(t.cursor().x, 2);
    assert!(!t.row(0)[0].has_combining());
}

#[test]
fn default_cursor_style_applies_until_the_application_sets_one() {
    let mut t = term(10, 3);
    t.set_default_cursor(dt_term::CursorShape::Bar, false);
    assert_eq!(t.cursor().shape, dt_term::CursorShape::Bar);
    assert!(!t.cursor().blinking);
    feed(&mut t, "\x1b[4 q");
    assert_eq!(t.cursor().shape, dt_term::CursorShape::Underline);
    // A new default does not override the application's choice.
    t.set_default_cursor(dt_term::CursorShape::Block, true);
    assert_eq!(t.cursor().shape, dt_term::CursorShape::Underline);
    // DECSCUSR 0 goes back to the user's default, as xterm.js does.
    feed(&mut t, "\x1b[0 q");
    assert_eq!(t.cursor().shape, dt_term::CursorShape::Block);
    assert!(t.cursor().blinking);
    feed(&mut t, "\x1b[2 q\x1bc");
    assert_eq!(t.cursor().shape, dt_term::CursorShape::Block);
    assert!(t.cursor().blinking);
}
