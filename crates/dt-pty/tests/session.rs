//! PTY behavior with real child processes.
#![cfg(unix)]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::option_option)]

use dt_pty::{CommandSpec, PtySession, PtySink, SpawnConfig};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Recorder {
    output: Mutex<Vec<u8>>,
    exits: Mutex<Vec<Option<i32>>>,
    changed: Condvar,
}

impl PtySink for Recorder {
    fn output(&self, bytes: &[u8]) {
        self.output.lock().unwrap().extend_from_slice(bytes);
        self.changed.notify_all();
    }

    fn exited(&self, code: Option<i32>) {
        self.exits.lock().unwrap().push(code);
        self.changed.notify_all();
    }
}

impl Recorder {
    fn wait_output(&self, needle: &str) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut output = self.output.lock().unwrap();
        loop {
            if String::from_utf8_lossy(&output).contains(needle) {
                return true;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return false;
            }
            output = self.changed.wait_timeout(output, left).unwrap().0;
        }
    }

    fn wait_exit(&self) -> Option<Option<i32>> {
        let deadline = Instant::now() + Duration::from_secs(5);
        let mut exits = self.exits.lock().unwrap();
        while exits.is_empty() {
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                return None;
            }
            exits = self.changed.wait_timeout(exits, left).unwrap().0;
        }
        exits.first().copied()
    }
}

fn shell(script: &str) -> SpawnConfig {
    SpawnConfig {
        cols: 80,
        rows: 24,
        command: Some(CommandSpec::new("sh", ["-c", script])),
        cwd: None,
        env: Vec::new(),
    }
}

#[test]
fn echo_round_trip() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(shell("exec cat"), recorder.clone()).unwrap();
    session.write(b"ping-dusk\n".to_vec());
    assert!(recorder.wait_output("ping-dusk"));
    assert!(session.shutdown());
}

#[test]
fn exit_code_is_reported() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(shell("exit 7"), recorder.clone()).unwrap();
    assert_eq!(recorder.wait_exit(), Some(Some(7)));
    assert!(session.shutdown());
}

#[test]
fn resize_reaches_child() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(
        shell("echo ready; read x; stty size; sleep 5"),
        recorder.clone(),
    )
    .unwrap();
    assert!(recorder.wait_output("ready"));
    session.resize(33, 11);
    session.write(b"go\n".to_vec());
    assert!(recorder.wait_output("11 33"));
    assert!(session.shutdown());
}

struct Gate {
    calls: AtomicUsize,
    open: Mutex<bool>,
    opened: Condvar,
}

impl PtySink for Gate {
    fn output(&self, _bytes: &[u8]) {
        self.calls.fetch_add(1, Ordering::SeqCst);
        let mut open = self.open.lock().unwrap();
        while !*open {
            open = self.opened.wait(open).unwrap();
        }
    }

    fn exited(&self, _code: Option<i32>) {}
}

#[test]
fn blocked_sink_applies_backpressure() {
    let gate = Arc::new(Gate {
        calls: AtomicUsize::new(0),
        open: Mutex::new(false),
        opened: Condvar::new(),
    });
    let session = PtySession::spawn(
        shell("while :; do echo aaaaaaaaaaaaaaaa; done"),
        gate.clone(),
    )
    .unwrap();
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls.load(Ordering::SeqCst) == 0 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(250));
    assert_eq!(gate.calls.load(Ordering::SeqCst), 1);
    *gate.open.lock().unwrap() = true;
    gate.opened.notify_all();
    let deadline = Instant::now() + Duration::from_secs(5);
    while gate.calls.load(Ordering::SeqCst) < 3 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(gate.calls.load(Ordering::SeqCst) >= 3);
    assert!(session.shutdown());
}

#[test]
fn write_does_not_block_caller() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(shell("exec sleep 30"), recorder).unwrap();
    let start = Instant::now();
    for _ in 0..64 {
        session.write(vec![b'x'; 64 * 1024]);
    }
    assert!(start.elapsed() < Duration::from_millis(200));
    assert!(session.shutdown());
}

#[test]
fn shutdown_stops_threads() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(shell("exec sleep 30"), recorder).unwrap();
    let start = Instant::now();
    assert!(session.shutdown());
    assert!(start.elapsed() < Duration::from_secs(3));
}

#[test]
fn shell_exit_reports_once() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(shell("echo bye"), recorder.clone()).unwrap();
    assert_eq!(recorder.wait_exit(), Some(Some(0)));
    assert!(recorder.wait_output("bye"));
    std::thread::sleep(Duration::from_millis(200));
    assert_eq!(recorder.exits.lock().unwrap().len(), 1);
    assert!(session.shutdown());
    assert_eq!(recorder.exits.lock().unwrap().len(), 1);
}

#[test]
fn default_cwd_is_the_launch_directory() {
    let recorder = Arc::new(Recorder::default());
    let session =
        PtySession::spawn(shell("pwd; echo done-pwd; sleep 5"), recorder.clone()).unwrap();
    assert!(recorder.wait_output("done-pwd"));
    let expected = std::env::current_dir().unwrap().canonicalize().unwrap();
    assert!(recorder.wait_output(expected.to_str().unwrap()));
    assert!(session.shutdown());
}

fn wait_released(recorder: &Arc<Recorder>) {
    let deadline = Instant::now() + Duration::from_secs(3);
    while Arc::strong_count(recorder) > 1 && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert_eq!(
        Arc::strong_count(recorder),
        1,
        "the session still holds the sink"
    );
}

fn sh_config(script: &str) -> SpawnConfig {
    SpawnConfig {
        cols: 80,
        rows: 24,
        command: Some(CommandSpec::new("sh", ["-c".to_owned(), script.to_owned()])),
        cwd: None,
        env: Vec::new(),
    }
}

#[test]
fn dropping_session_hangs_up_child_and_releases_sink() {
    let recorder = Arc::new(Recorder::default());
    let session =
        PtySession::spawn(sh_config("echo ready:$$:; exec sleep 30"), recorder.clone()).unwrap();
    assert!(recorder.wait_output("ready:"));
    let output = String::from_utf8_lossy(&recorder.output.lock().unwrap()).into_owned();
    let pid = output.split(':').nth(1).unwrap().to_owned();
    drop(session);
    wait_released(&recorder);
    let deadline = Instant::now() + Duration::from_secs(3);
    let state = format!("/proc/{pid}/stat");
    let alive = || {
        std::fs::read_to_string(&state).is_ok_and(|stat| {
            stat.rsplit(')')
                .next()
                .is_some_and(|rest| !rest.trim_start().starts_with('Z'))
        })
    };
    while alive() && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(5));
    }
    assert!(!alive(), "child survived the closed session");
}

#[test]
fn dropping_session_releases_sink_when_child_ignores_hangup() {
    let recorder = Arc::new(Recorder::default());
    let session = PtySession::spawn(
        sh_config("trap '' HUP; echo ready; sleep 6"),
        recorder.clone(),
    )
    .unwrap();
    assert!(recorder.wait_output("ready"));
    drop(session);
    wait_released(&recorder);
}
