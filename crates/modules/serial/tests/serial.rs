//! Serial output processing and session.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_mod_serial::{OutputMode, SerialDecoder, hexdump_line};

#[test]
fn bare_lf_becomes_a_terminal_newline() {
    let mut decoder = SerialDecoder::new(OutputMode::Text, false);
    assert_eq!(decoder.decode(b"a\nb\r\nc", "T"), b"a\r\nb\r\nc");
}

#[test]
fn crlf_split_across_reads_is_not_doubled() {
    let mut decoder = SerialDecoder::new(OutputMode::Text, false);
    assert_eq!(decoder.decode(b"a\r", "T"), b"a\r");
    assert_eq!(decoder.decode(b"\nb", "T"), b"\nb");
}

#[test]
fn timestamps_prefix_each_line() {
    let mut decoder = SerialDecoder::new(OutputMode::Text, true);
    assert_eq!(
        decoder.decode(b"one\ntw", "12:00:00"),
        b"[12:00:00] one\r\n[12:00:00] tw"
    );
    assert_eq!(
        decoder.decode(b"o\nthree", "12:00:01"),
        b"o\r\n[12:00:01] three"
    );
}

#[test]
fn hexdump_formats_a_line() {
    assert_eq!(
        hexdump_line(0x10, b"AB\x00"),
        "00000010  41 42 00                                         |AB.|"
    );
}

#[test]
fn hexdump_mode_buffers_full_rows() {
    let mut decoder = SerialDecoder::new(OutputMode::Hexdump, false);
    assert!(decoder.decode(b"0123456789", "T").is_empty());
    let out = String::from_utf8(decoder.decode(b"abcdefghij", "T")).unwrap();
    assert!(out.starts_with("00000000  30 31"), "{out}");
    assert!(out.ends_with("|0123456789abcdef|\r\n"), "{out}");
    let rest = String::from_utf8(decoder.flush()).unwrap();
    assert!(rest.starts_with("00000010  67 68 69 6a"), "{rest}");
}

#[test]
fn control_bytes_in_hexdump_are_not_interpreted() {
    let line = hexdump_line(0, b"\x1b[31m");
    assert!(!line.contains('\u{1b}'));
}

// A pty stands in for the port; macOS refuses serial ioctls on a pty.
#[cfg(target_os = "linux")]
#[test]
fn session_exchanges_data_over_a_port() {
    use dt_mod_serial::{InputMode, NewlineConversion, SerialConfig, SerialSession};
    use dt_pty::{PtySink, TerminalBackend};
    use portable_pty::{PtySize, native_pty_system};
    use std::io::{Read, Write};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Recorder(Mutex<Vec<u8>>);

    impl PtySink for Recorder {
        fn output(&self, bytes: &[u8]) {
            self.0.lock().unwrap().extend_from_slice(bytes);
        }

        fn exited(&self, _: Option<i32>) {}
    }

    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let path = pair.master.tty_name().unwrap().display().to_string();
    let mut device_out = pair.master.take_writer().unwrap();
    let mut device_in = pair.master.try_clone_reader().unwrap();
    let sink = Arc::new(Recorder::default());
    let config = SerialConfig {
        path,
        baud: 115_200,
        input: InputMode::Normal,
        input_newlines: NewlineConversion::CrLf,
        output: OutputMode::Text,
        output_newlines: NewlineConversion::None,
        timestamps: false,
    };
    let session = SerialSession::open(&config, sink.clone()).unwrap();
    device_out.write_all(b"boot ok").unwrap();
    device_out.flush().unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while !sink.0.lock().unwrap().ends_with(b"boot ok") && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(sink.0.lock().unwrap().ends_with(b"boot ok"));
    TerminalBackend::write(&session, b"go\r".to_vec());
    let mut received = Vec::new();
    let mut buffer = [0; 16];
    while !received.ends_with(b"go\r\n") {
        let count = device_in.read(&mut buffer).unwrap();
        received.extend_from_slice(&buffer[..count]);
    }
    drop(session);
    let deadline = Instant::now() + Duration::from_secs(2);
    while Arc::strong_count(&sink) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        Arc::strong_count(&sink),
        1,
        "the reader thread did not stop"
    );
}

#[test]
fn readline_sends_whole_lines() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::Readline);
    let typed = editor.feed_terminal(b"ab\x7fc");
    assert!(typed.to_port.is_empty(), "nothing is sent before Enter");
    let screen = String::from_utf8(typed.to_screen).unwrap();
    assert!(
        screen.contains('a') && screen.ends_with("> ac"),
        "{screen:?}"
    );
    let entered = editor.feed_terminal(b"\r");
    assert_eq!(entered.to_port, b"ac\n");
    assert!(entered.to_screen.starts_with(b"\r\n"));
    assert!(editor.feed_terminal(b"\r").to_port == b"\n");
}

#[test]
fn readline_ctrl_u_clears_the_line() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::Readline);
    editor.feed_terminal(b"abc\x15d");
    assert_eq!(editor.feed_terminal(b"\r").to_port, b"d\n");
}

#[test]
fn readline_hex_parses_tokens() {
    use dt_mod_serial::parse_hex_line;
    assert_eq!(
        parse_hex_line("0x41 42  4344").unwrap(),
        vec![0x41, 0x42, 0x43, 0x44]
    );
    assert!(parse_hex_line("zz").is_err());
    assert!(parse_hex_line("414").is_err());
}

#[test]
fn readline_hex_sends_bytes_and_refuses_bad_lines() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::ReadlineHex);
    assert_eq!(editor.feed_terminal(b"41 42\r").to_port, b"AB");
    let bad = editor.feed_terminal(b"zz\r");
    assert!(bad.to_port.is_empty());
    let screen = String::from_utf8(bad.to_screen).unwrap();
    assert!(
        screen.contains("\x1b[31m"),
        "a red service line: {screen:?}"
    );
    assert!(screen.ends_with("hex> zz"), "kept for fixing: {screen:?}");
}

#[test]
fn local_echo_echoes_with_crlf() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::LocalEcho);
    let fed = editor.feed_terminal(b"a\r");
    assert_eq!(fed.to_screen, b"a\r\n");
    assert_eq!(fed.to_port, b"a\r");
    let normal = LineEditor::new(InputMode::Normal).feed_terminal(b"a\r");
    assert!(normal.to_screen.is_empty());
    assert_eq!(normal.to_port, b"a\r");
}

#[test]
fn prompt_moves_below_output() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::Readline);
    editor.feed_terminal(b"ac");
    let clear = editor.before_output();
    assert!(clear.starts_with(b"\r"), "{clear:?}");
    assert!(
        clear.windows(4).any(|w| w == b"\x1b[2K"),
        "clears the line: {clear:?}"
    );
    assert!(editor.before_output().is_empty(), "only once");
    assert!(editor.after_output().ends_with(b"> ac"));
    assert!(LineEditor::new(InputMode::Normal).after_output().is_empty());
}

#[test]
fn newline_conversion_follows_tabby() {
    use dt_mod_serial::{NewlineConversion, replace_newlines};
    assert_eq!(
        replace_newlines(b"a\r\nb", NewlineConversion::None),
        b"a\r\nb"
    );
    assert_eq!(
        replace_newlines(b"a\nb", NewlineConversion::ImplicitCr),
        b"a\r\nb"
    );
    assert_eq!(
        replace_newlines(b"a\rb", NewlineConversion::ImplicitLf),
        b"a\r\nb"
    );
    assert_eq!(
        replace_newlines(b"a\r\nb\rc\n", NewlineConversion::Lf),
        b"a\nb\nc\n"
    );
    assert_eq!(replace_newlines(b"a\r", NewlineConversion::CrLf), b"a\r\n");
    assert_eq!(replace_newlines(b"a\r\nb", NewlineConversion::Cr), b"a\rb");
    assert_eq!(
        replace_newlines(b"a\r\nb\n", NewlineConversion::Strip),
        b"ab"
    );
}

/// A sink that answers output by writing to the session, as login scripts do, must not deadlock.
// A pty stands in for the port; macOS refuses serial ioctls on a pty.
#[cfg(target_os = "linux")]
#[test]
fn sink_may_write_back_from_output() {
    use dt_mod_serial::{InputMode, NewlineConversion, SerialConfig, SerialSession};
    use dt_pty::{PtySink, TerminalBackend};
    use portable_pty::{PtySize, native_pty_system};
    use std::io::{Read, Write};
    use std::sync::{Arc, OnceLock, Weak};

    #[derive(Default)]
    struct Answer(OnceLock<Weak<SerialSession>>);

    impl PtySink for Answer {
        fn output(&self, bytes: &[u8]) {
            if bytes.windows(6).any(|w| w == b"login:")
                && let Some(session) = self.0.get().and_then(Weak::upgrade)
            {
                TerminalBackend::write(&*session, b"dusk\r".to_vec());
            }
        }

        fn exited(&self, _: Option<i32>) {}
    }

    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let path = pair.master.tty_name().unwrap().display().to_string();
    let mut device_out = pair.master.take_writer().unwrap();
    let mut device_in = pair.master.try_clone_reader().unwrap();
    let sink = Arc::new(Answer::default());
    let config = SerialConfig {
        path,
        baud: 115_200,
        input: InputMode::Readline,
        input_newlines: NewlineConversion::None,
        output: OutputMode::Text,
        output_newlines: NewlineConversion::None,
        timestamps: false,
    };
    let session = Arc::new(SerialSession::open(&config, sink.clone()).unwrap());
    sink.0.set(Arc::downgrade(&session)).unwrap();
    device_out.write_all(b"login:").unwrap();
    device_out.flush().unwrap();
    let mut received = Vec::new();
    let mut buffer = [0; 16];
    while !received.ends_with(b"dusk\n") {
        let count = device_in.read(&mut buffer).unwrap();
        received.extend_from_slice(&buffer[..count]);
    }
}

#[test]
fn backoff_doubles_to_ten_seconds() {
    use dt_mod_serial::Backoff;
    use std::time::Duration;
    let mut backoff = Backoff::new();
    let delays: Vec<u64> = (0..6).map(|_| backoff.next_delay().as_secs()).collect();
    assert_eq!(delays, [1, 2, 4, 8, 10, 10]);
    backoff.reset();
    assert_eq!(backoff.next_delay(), Duration::from_secs(1));
}

#[test]
fn lone_escape_does_not_swallow_the_next_key() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::Readline);
    editor.feed_terminal(b"ab");
    assert_eq!(editor.feed_terminal(b"\x1b\r").to_port, b"ab\n");
    editor.feed_terminal(b"\x1bx");
    assert_eq!(editor.pending(), b"x");
    // Arrow keys are still ignored.
    editor.feed_terminal(b"\x1b[A\x1bOB");
    assert_eq!(editor.pending(), b"x");
}

#[test]
fn hex_digits_must_be_hex() {
    use dt_mod_serial::parse_hex_line;
    assert!(parse_hex_line("+4").is_err());
    assert!(parse_hex_line("0x+4").is_err());
    assert!(parse_hex_line("-1").is_err());
    assert_eq!(parse_hex_line("aF").unwrap(), [0xaf]);
}

#[test]
fn invalid_hex_line_stays_pending() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::ReadlineHex);
    let bad = editor.feed_terminal(b"41 zz\r");
    assert!(bad.to_port.is_empty());
    assert!(bad.to_screen.windows(5).any(|w| w == b"\x1b[31m"));
    assert_eq!(editor.pending(), b"41 zz", "kept so the user can fix it");
    assert!(bad.to_screen.ends_with(b"hex> 41 zz"));
    editor.feed_terminal(b"\x7f\x7f42");
    assert_eq!(editor.feed_terminal(b"\r").to_port, b"AB");
    assert!(editor.pending().is_empty());
}

#[test]
fn closed_port_holds_lines_and_refuses_keys() {
    use dt_mod_serial::{InputMode, LineEditor};
    let mut editor = LineEditor::new(InputMode::Readline);
    let fed = editor.feed_offline(b"ab\r");
    assert!(fed.to_port.is_empty());
    assert_eq!(editor.pending(), b"ab");
    assert_eq!(
        editor.feed_terminal(b"\r").to_port,
        b"ab\n",
        "sent once the port is back"
    );
    let mut echo = LineEditor::new(InputMode::LocalEcho);
    let fed = echo.feed_offline(b"x");
    assert!(fed.to_port.is_empty());
    let screen = String::from_utf8(fed.to_screen).unwrap();
    assert!(
        screen.contains("Port closed") && !screen.contains('x'),
        "{screen:?}"
    );
}

// A pty stands in for the port; macOS refuses serial ioctls on a pty.
#[cfg(target_os = "linux")]
mod port {
    use dt_mod_serial::{
        InputMode, LineEditor, NewlineConversion, OutputMode, SerialConfig, SerialSession,
    };
    use dt_pty::{PtySink, TerminalBackend};
    use portable_pty::{PtyPair, PtySize, native_pty_system};
    use std::io::{Read, Write};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{Duration, Instant};

    #[derive(Default)]
    struct Recorder {
        output: Mutex<Vec<u8>>,
        exited: AtomicBool,
    }

    impl PtySink for Recorder {
        fn output(&self, bytes: &[u8]) {
            self.output.lock().unwrap().extend_from_slice(bytes);
        }

        fn exited(&self, _: Option<i32>) {
            self.exited.store(true, Ordering::Release);
        }
    }

    fn wait(what: &str, done: impl Fn() -> bool) {
        let deadline = Instant::now() + Duration::from_secs(3);
        while !done() {
            assert!(Instant::now() < deadline, "timed out waiting: {what}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    /// A device on a new pty, reached through `link` as a stable port path.
    fn plug(link: &Path) -> PtyPair {
        let pair = native_pty_system().openpty(PtySize::default()).unwrap();
        let _ = std::fs::remove_file(link);
        std::os::unix::fs::symlink(pair.master.tty_name().unwrap(), link).unwrap();
        pair
    }

    fn readline(path: &Path) -> SerialConfig {
        SerialConfig {
            path: path.display().to_string(),
            baud: 115_200,
            input: InputMode::Readline,
            input_newlines: NewlineConversion::None,
            output: OutputMode::Text,
            output_newlines: NewlineConversion::None,
            timestamps: false,
        }
    }

    fn link(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dt-serial-{}-{name}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("port")
    }

    /// Reads what the device got until `want` arrives, or a short quiet time passes.
    fn device_reads(reader: &mut Box<dyn Read + Send>, want: &[u8]) -> Vec<u8> {
        let received = Arc::new(Mutex::new(Vec::new()));
        let mut reader = std::mem::replace(reader, Box::new(std::io::empty()));
        let shared = received.clone();
        std::thread::spawn(move || {
            let mut buffer = [0; 64];
            while let Ok(count) = reader.read(&mut buffer) {
                if count == 0 {
                    break;
                }
                shared.lock().unwrap().extend_from_slice(&buffer[..count]);
            }
        });
        let deadline = Instant::now() + Duration::from_millis(800);
        while Instant::now() < deadline && !received.lock().unwrap().ends_with(want) {
            std::thread::sleep(Duration::from_millis(5));
        }
        received.lock().unwrap().clone()
    }

    /// A session replaced or closed by the app must not report an end: the pane would take
    /// it for the end of the next connection.
    #[test]
    fn stopped_session_does_not_report_an_end() {
        let link = link("stopped");
        let pair = plug(&link);
        let sink = Arc::new(Recorder::default());
        let session = SerialSession::open(&readline(&link), sink.clone()).unwrap();
        drop(session);
        wait("reader stops", || Arc::strong_count(&sink) == 1);
        assert!(!sink.exited.load(Ordering::Acquire));
        drop(pair);
    }

    #[test]
    fn enter_on_a_closed_port_keeps_the_line() {
        let link = link("closed");
        let pair = plug(&link);
        let sink = Arc::new(Recorder::default());
        let session = SerialSession::open(&readline(&link), sink.clone()).unwrap();
        TerminalBackend::write(&session, b"ab".to_vec());
        drop(pair);
        wait("exited", || sink.exited.load(Ordering::Acquire));
        sink.output.lock().unwrap().clear();
        TerminalBackend::write(&session, b"\r".to_vec());
        let screen = String::from_utf8(sink.output.lock().unwrap().clone()).unwrap();
        assert!(screen.contains("Port closed"), "{screen:?}");
        assert!(
            screen.ends_with("> ab"),
            "the line is still pending: {screen:?}"
        );
    }

    #[test]
    fn reconnects_when_port_returns() {
        let link = link("returns");
        let config = readline(&link);
        let editor = Arc::new(Mutex::new(LineEditor::new(config.input)));
        let first = plug(&link);
        let sink = Arc::new(Recorder::default());
        let session =
            SerialSession::open_with_editor(&config, editor.clone(), sink.clone()).unwrap();
        TerminalBackend::write(&session, b"ab".to_vec());
        // Unplugged: the session ends, and Enter on the dead port sends nothing.
        drop(first);
        wait("exited", || sink.exited.load(Ordering::Acquire));
        // Enter on the dead port gives nothing for the port and leaves the line pending.
        let mut probe = editor.lock().unwrap().clone();
        assert!(probe.feed_offline(b"\r").to_port.is_empty());
        TerminalBackend::write(&session, b"\r".to_vec());
        assert_eq!(
            editor.lock().unwrap().pending(),
            b"ab",
            "not taken for sending"
        );
        drop(session);
        std::fs::remove_file(&link).unwrap();
        // Plugged back on a new pty: the same config and editor open it again.
        let second = plug(&link);
        let mut second_in = second.master.try_clone_reader().unwrap();
        let sink = Arc::new(Recorder::default());
        let session =
            SerialSession::open_with_editor(&config, editor.clone(), sink.clone()).unwrap();
        assert_eq!(
            editor.lock().unwrap().pending(),
            b"ab",
            "pending text survives"
        );
        TerminalBackend::write(&session, b"c\r".to_vec());
        assert_eq!(
            device_reads(&mut second_in, b"abc\n"),
            b"abc\n",
            "sent once"
        );
        let mut writer = second.master.take_writer().unwrap();
        writer.write_all(b"hello").unwrap();
        writer.flush().unwrap();
        wait("bytes flow", || {
            sink.output
                .lock()
                .unwrap()
                .windows(5)
                .any(|w| w == b"hello")
        });
    }
}
