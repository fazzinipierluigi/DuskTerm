//! Telnet protocol and session.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_mod_telnet::{TelnetFilter, TelnetSession, escape_input};
use dt_pty::PtySink;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;
const ECHO: u8 = 1;
const SGA: u8 = 3;
const TTYPE: u8 = 24;
const NAWS: u8 = 31;

fn filter() -> TelnetFilter {
    TelnetFilter::new(80, 24)
}

#[test]
fn plain_data_passes_through() {
    let out = filter().feed(b"hello");
    assert_eq!(out.data, b"hello");
    assert!(out.replies.is_empty());
}

#[test]
fn escaped_iac_is_data() {
    assert_eq!(
        filter().feed(&[b'a', IAC, IAC, b'b']).data,
        [b'a', IAC, b'b']
    );
}

#[test]
fn sequence_split_across_reads() {
    let mut telnet = filter();
    assert!(telnet.feed(&[IAC]).data.is_empty());
    let out = telnet.feed(&[WILL, ECHO, b'x']);
    assert_eq!(out.data, b"x");
    assert_eq!(out.replies, [IAC, DO, ECHO]);
}

#[test]
fn unsupported_options_are_refused() {
    assert_eq!(filter().feed(&[IAC, WILL, 99]).replies, [IAC, DONT, 99]);
    assert_eq!(filter().feed(&[IAC, DO, 99]).replies, [IAC, WONT, 99]);
}

#[test]
fn repeated_negotiation_does_not_loop() {
    let mut telnet = filter();
    assert_eq!(telnet.feed(&[IAC, WILL, SGA]).replies, [IAC, DO, SGA]);
    assert!(telnet.feed(&[IAC, WILL, SGA]).replies.is_empty());
}

#[test]
fn window_size_is_reported() {
    let mut telnet = filter();
    let out = telnet.feed(&[IAC, DO, NAWS]);
    assert_eq!(
        out.replies,
        [IAC, WILL, NAWS, IAC, SB, NAWS, 0, 80, 0, 24, IAC, SE]
    );
    assert_eq!(
        telnet.resize(300, 255),
        [IAC, SB, NAWS, 1, 44, 0, IAC, 255, IAC, SE]
    );
}

#[test]
fn terminal_type_is_reported() {
    let mut telnet = filter();
    assert_eq!(telnet.feed(&[IAC, DO, TTYPE]).replies, [IAC, WILL, TTYPE]);
    let out = telnet.feed(&[IAC, SB, TTYPE, 1, IAC, SE]);
    let mut expected = vec![IAC, SB, TTYPE, 0];
    expected.extend_from_slice(b"xterm-256color");
    expected.extend_from_slice(&[IAC, SE]);
    assert_eq!(out.replies, expected);
}

#[test]
fn oversized_subnegotiation_is_dropped() {
    let mut telnet = filter();
    let mut bytes = vec![IAC, SB, TTYPE];
    bytes.extend(std::iter::repeat_n(7, 100_000));
    bytes.extend_from_slice(&[IAC, SE, b'k']);
    assert_eq!(telnet.feed(&bytes).data, b"k");
}

#[test]
fn input_escapes_iac() {
    assert_eq!(escape_input(&[1, IAC, 2]), [1, IAC, IAC, 2]);
}

#[derive(Default)]
struct Recorder {
    output: Mutex<Vec<u8>>,
    exited: Mutex<bool>,
    changed: Condvar,
}

impl PtySink for Recorder {
    fn output(&self, bytes: &[u8]) {
        self.output.lock().unwrap().extend_from_slice(bytes);
        self.changed.notify_all();
    }

    fn exited(&self, _: Option<i32>) {
        *self.exited.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

#[test]
fn session_exchanges_data_and_ends() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        stream.write_all(&[IAC, WILL, ECHO]).unwrap();
        stream.write_all(b"login: ").unwrap();
        let mut received = Vec::new();
        let mut buffer = [0; 64];
        while !received.ends_with(b"dusk") {
            let count = stream.read(&mut buffer).unwrap();
            received.extend_from_slice(&buffer[..count]);
        }
        received
    });
    let sink = Arc::new(Recorder::default());
    let session = TelnetSession::connect("127.0.0.1", port, 80, 24, sink.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(3);
    while sink.output.lock().unwrap().is_empty() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    session.write(b"dusk".to_vec());
    let received = server.join().unwrap();
    assert!(received.starts_with(&[IAC, DO, ECHO]));
    let deadline = Instant::now() + Duration::from_secs(3);
    while !*sink.exited.lock().unwrap() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(*sink.exited.lock().unwrap());
    assert_eq!(sink.output.lock().unwrap().as_slice(), b"login: ");
}

#[test]
fn flood_of_requests_from_a_server_that_never_reads_is_bounded() {
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let request = [IAC, SB, TTYPE, 1, IAC, SE].repeat(10_000);
        while stream.write_all(&request).is_ok() {}
    });
    let sink = Arc::new(Recorder::default());
    let _session = TelnetSession::connect("127.0.0.1", port, 80, 24, sink.clone()).unwrap();
    let deadline = Instant::now() + Duration::from_secs(10);
    while !*sink.exited.lock().unwrap() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(10));
    }
    assert!(
        *sink.exited.lock().unwrap(),
        "the connection kept queueing replies"
    );
}
