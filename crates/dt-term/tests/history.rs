//! Scrollback compaction and reflow.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]

use dt_term::{BOLD, Terminal, TerminalConfig, indexed};

fn term(cols: u16, rows: u16, scrollback: usize) -> Terminal {
    Terminal::new(TerminalConfig {
        cols,
        rows,
        scrollback,
    })
}

fn scroll_out(t: &mut Terminal, rows: usize) {
    for _ in 0..rows {
        t.feed(b"\r\n");
    }
}

#[test]
fn compaction_round_trips_cells() {
    let mut t = term(20, 3, 100);
    t.feed("\x1b[31;1mred\x1b[0m e\u{301} 界x\r\n".as_bytes());
    scroll_out(&mut t, 4);
    t.scroll_by(isize::MAX);
    assert_eq!(t.display_text(0), "red e\u{301} 界x");
    let row = t.display_row(0);
    assert_eq!(row.len(), 20);
    assert_eq!(row[0].fg, indexed(1));
    assert_eq!(row[2].style_flags(), BOLD);
    assert_eq!(row[3].style_flags(), 0);
    assert!(row[4].has_combining());
    assert!(row[6].is_wide() && row[7].is_spacer());
}

#[test]
fn history_cap_evicts_oldest_block_lines() {
    let mut t = term(10, 2, 300);
    for n in 0..1000 {
        t.feed(format!("{n}\r\n").as_bytes());
    }
    assert_eq!(t.history_len(), 300);
    t.scroll_by(isize::MAX);
    assert_eq!(t.display_text(0), "699");
}

#[test]
fn reflow_keeps_text_with_room() {
    // 300 lines of 18 cells need 900 rows at 7 columns, inside the 1000-row cap.
    let mut t = term(10, 3, 1000);
    for n in 0..300 {
        t.feed(format!("line-{n:04}-abcdefgh\r\n").as_bytes());
    }
    let before = t.logical_lines();
    t.resize(7, 3);
    assert_eq!(t.logical_lines(), before);
    t.resize(40, 5);
    assert_eq!(t.logical_lines(), before);
}

#[test]
fn reflow_keeps_real_space_before_wide() {
    let mut t = term(5, 3, 100);
    t.feed("abcd 界x\r\nabcd界y\r\n".as_bytes());
    let expected = vec!["abcd 界x".to_owned(), "abcd界y".to_owned()];
    assert_eq!(t.logical_lines(), expected);
    t.resize(20, 3);
    assert_eq!(t.logical_lines(), expected);
}

#[test]
fn reflow_preserves_cursor_logical_position() {
    let mut t = term(20, 4, 100);
    t.feed(b"first\r\n$ ");
    t.resize(5, 4);
    t.feed(b"typed");
    assert_eq!(t.logical_lines(), ["first", "$ typed"]);
    // The cursor's line keeps its rows like xterm.js; the line above it still reflows.
    t.resize(30, 4);
    t.feed(b"!");
    assert_eq!(t.logical_lines()[0], "first");
    assert_eq!(t.display_text(2), "ed!");
    t.feed(b"\r\n");
    t.resize(5, 4);
    t.resize(30, 4);
    assert_eq!(t.logical_lines()[1].replace(' ', ""), "$typed!");
}

#[test]
fn alt_screen_does_not_enter_history() {
    let mut t = term(10, 2, 100);
    t.feed(b"\x1b[?1049h");
    for n in 0..20 {
        t.feed(format!("{n}\r\n").as_bytes());
    }
    assert_eq!(t.history_len(), 0);
    t.feed(b"\x1b[?1049l");
    assert_eq!(t.history_len(), 0);
}

#[test]
fn resize_1x1_with_wide_and_history_does_not_panic() {
    let mut t = term(10, 4, 100);
    for _ in 0..40 {
        t.feed("界e\u{301}abc 界\r\n".as_bytes());
    }
    t.feed(b"\x1b[?1049hx\x1b[?1049l");
    t.resize(1, 1);
    t.feed("界ab\r\n".as_bytes());
    let (cols, rows) = t.size();
    assert!(t.cursor().x < cols && t.cursor().y < rows);
    t.resize(80, 24);
    t.feed(b"ok");
    assert!(t.cursor().x < 80 && t.cursor().y < 24);
}

#[test]
fn scroll_offset_stable_while_output_arrives() {
    let mut t = term(10, 3, 500);
    for n in 0..100 {
        t.feed(format!("{n}\r\n").as_bytes());
    }
    t.scroll_by(5);
    let seen = t.display_text(0);
    for n in 100..150 {
        t.feed(format!("{n}\r\n").as_bytes());
    }
    assert_eq!(t.display_text(0), seen);
    assert_eq!(t.scroll_offset(), 55);
    t.scroll_to_bottom();
    assert_eq!(t.scroll_offset(), 0);
}

fn status_kib(key: &str) -> i64 {
    std::fs::read_to_string("/proc/self/status")
        .unwrap()
        .lines()
        .find(|line| line.starts_with(key))
        .and_then(|line| line.split_whitespace().nth(1))
        .and_then(|value| value.parse().ok())
        .unwrap()
}

#[test]
#[ignore = "child process of reflow_peak_is_bounded"]
fn reflow_peak_child() {
    let mut t = term(200, 24, 10_000);
    let mut state = 0x9E37_79B9_7F4A_7C15_u64;
    let mut data = Vec::with_capacity(10_100 * 230);
    for _ in 0..10_100 {
        data.extend_from_slice(b"\x1b[32m");
        for _ in 0..200 {
            state ^= state << 13;
            state ^= state >> 7;
            state ^= state << 17;
            data.push(33 + (state % 94) as u8);
        }
        data.extend_from_slice(b"\x1b[0m\r\n");
    }
    t.feed(&data);
    drop(data);
    std::fs::write("/proc/self/clear_refs", "5").unwrap();
    let before = status_kib("VmRSS:");
    t.resize(133, 24);
    println!("PEAK_KIB={}", status_kib("VmHWM:") - before);
}

#[cfg(target_os = "linux")]
#[test]
fn reflow_peak_is_bounded() {
    let output = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "reflow_peak_child",
            "--ignored",
            "--nocapture",
            "--test-threads=1",
        ])
        .output()
        .unwrap();
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(output.status.success(), "{text}");
    let peak: i64 = text
        .split("PEAK_KIB=")
        .nth(1)
        .unwrap()
        .split_whitespace()
        .next()
        .unwrap()
        .parse()
        .unwrap();
    assert!(peak <= 8 * 1024, "reflow added {peak} KiB at peak");
}

#[test]
fn reflow_keeps_cursor_on_its_logical_line() {
    let mut t = term(10, 4, 100);
    t.feed(b"aaaaaaaaaa\r\nbbbbbbbbbb\r\ncccccccccc\r\ndddddddddd\x1b[1;3H");
    t.resize(5, 4);
    t.feed(b"X");
    // The cursor's row is cut to the new width like xterm.js; the other rows reflow.
    assert_eq!(t.logical_lines()[..2], ["aaXaa", "bbbbbbbbbb"]);
}
