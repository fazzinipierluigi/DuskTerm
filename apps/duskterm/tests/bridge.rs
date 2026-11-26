//! Bridge between the PTY thread and the UI.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_pty::PtySink;
use dt_term::{Terminal, TerminalConfig};
use duskterm_app::bridge::TerminalBridge;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

fn bridge() -> (Arc<TerminalBridge>, Arc<AtomicUsize>) {
    let terminal = Arc::new(Mutex::new(Terminal::new(TerminalConfig {
        cols: 20,
        rows: 4,
        scrollback: 10,
    })));
    let wakes = Arc::new(AtomicUsize::new(0));
    let counter = wakes.clone();
    let bridge = TerminalBridge::new(terminal, move || {
        counter.fetch_add(1, Ordering::SeqCst);
    });
    (Arc::new(bridge), wakes)
}

#[test]
fn bridge_coalesces_wakes_until_frame() {
    let (bridge, wakes) = bridge();
    for _ in 0..50 {
        bridge.output(b"x");
    }
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    bridge.begin_frame();
    bridge.output(b"y");
    bridge.output(b"z");
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
}

#[test]
fn bridge_writes_terminal_replies_to_pty() {
    let (bridge, _) = bridge();
    let replies = Arc::new(Mutex::new(Vec::new()));
    let sink = replies.clone();
    bridge.set_reply_writer(move |bytes| sink.lock().unwrap().extend_from_slice(&bytes));
    bridge.output(b"\x1b[5n");
    assert_eq!(*replies.lock().unwrap(), b"\x1b[0n");
}

#[test]
fn bridge_keeps_replies_until_writer_is_set() {
    let (bridge, _) = bridge();
    bridge.output(b"\x1b[5n");
    let replies = Arc::new(Mutex::new(Vec::new()));
    let sink = replies.clone();
    bridge.set_reply_writer(move |bytes| sink.lock().unwrap().extend_from_slice(&bytes));
    assert_eq!(*replies.lock().unwrap(), b"\x1b[0n");
}

#[test]
fn bridge_reports_child_exit() {
    let (bridge, wakes) = bridge();
    assert_eq!(bridge.exit_status(), None);
    bridge.exited(Some(3));
    assert_eq!(bridge.exit_status(), Some(Some(3)));
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
}

#[test]
fn bridge_watchdog_rearms_wake_without_a_frame() {
    let (bridge, wakes) = bridge();
    bridge.output(b"a");
    bridge.output(b"b");
    assert_eq!(wakes.load(Ordering::SeqCst), 1);
    bridge.watchdog_tick();
    bridge.output(b"c");
    assert_eq!(wakes.load(Ordering::SeqCst), 2);
}

#[cfg(feature = "save-output")]
#[test]
fn bridge_tap_sees_output_until_cleared() {
    let (bridge, _) = bridge();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let copy = seen.clone();
    bridge.set_tap(Some(move |bytes: &[u8]| {
        copy.lock().unwrap().extend_from_slice(bytes);
        true
    }));
    bridge.output(b"one ");
    bridge.set_tap(None::<fn(&[u8]) -> bool>);
    bridge.output(b"two");
    assert_eq!(*seen.lock().unwrap(), b"one ");
}
