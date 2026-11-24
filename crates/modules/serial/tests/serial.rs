//! Serial output processing and session.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_mod_serial::{NewlineMode, OutputMode, SerialDecoder, encode_input, hexdump_line};

#[test]
fn newline_modes_convert_input() {
    assert_eq!(encode_input(b"a\r", NewlineMode::Cr), b"a\r");
    assert_eq!(encode_input(b"a\r", NewlineMode::Lf), b"a\n");
    assert_eq!(encode_input(b"a\r", NewlineMode::CrLf), b"a\r\n");
}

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

#[cfg(unix)]
#[test]
fn session_exchanges_data_over_a_port() {
    use dt_mod_serial::{SerialConfig, SerialSession};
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
        newline: NewlineMode::CrLf,
        output: OutputMode::Text,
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
