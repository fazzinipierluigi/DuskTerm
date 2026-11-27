//! Windows: output of a large `type` through `ConPTY`, measured without any UI.
//!
//! `conpty_type_measure` is ignored: run it by hand (on Windows or under Wine) with
//! `--ignored --nocapture`, and `DT_PTY_BENCH_MB` for the file size (default 10).
#![cfg(windows)]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_pty::{CommandSpec, PtySession, PtySink, SpawnConfig};
use std::io::Write as _;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

#[derive(Default)]
struct Counter {
    bytes: AtomicU64,
    reads: AtomicU64,
    largest: AtomicU64,
    exited: Mutex<bool>,
    changed: Condvar,
}

impl PtySink for Counter {
    fn output(&self, bytes: &[u8]) {
        let length = bytes.len() as u64;
        self.bytes.fetch_add(length, Ordering::Relaxed);
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.largest.fetch_max(length, Ordering::Relaxed);
    }

    fn exited(&self, _: Option<i32>) {
        *self.exited.lock().unwrap() = true;
        self.changed.notify_all();
    }
}

fn data_file(mega_bytes: u64) -> std::path::PathBuf {
    let path = std::env::temp_dir().join(format!("dt-pty-type-{mega_bytes}.txt"));
    let line = b"DuskTerm benchmark line: the quick brown fox jumps over the lazy dog 0123456789 ABCDEFGHIJ\r\n";
    let mut block = Vec::with_capacity(1 << 20);
    while block.len() < 1 << 20 {
        block.extend_from_slice(line);
    }
    block.truncate(1 << 20);
    let mut file = std::fs::File::create(&path).unwrap();
    for _ in 0..mega_bytes {
        file.write_all(&block).unwrap();
    }
    path
}

/// The pipe conhost writes `ConPTY` output into holds more than one page (the 4 KiB default).
#[test]
fn conpty_output_pipe_is_large() {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::System::Pipes::GetNamedPipeInfo;
    let buffer = portable_pty::win::conpty::PIPE_BUFFER;
    assert!(buffer >= 64 * 1024);
    let (read, _write) = portable_pty::win::conpty::pipe(buffer).unwrap();
    let (mut flags, mut out_size, mut in_size, mut instances) = (0, 0, 0, 0);
    // SAFETY: a live pipe handle and four out parameters.
    #[allow(unsafe_code)]
    let ok = unsafe {
        GetNamedPipeInfo(
            read.as_raw_handle(),
            &raw mut flags,
            &raw mut out_size,
            &raw mut in_size,
            &raw mut instances,
        )
    };
    assert_ne!(ok, 0, "{}", std::io::Error::last_os_error());
    assert!(
        in_size.max(out_size) >= buffer,
        "in {in_size}, out {out_size}"
    );
}

#[test]
#[ignore = "a measurement, not a check: run by hand with --ignored --nocapture"]
fn conpty_type_measure() {
    let mega_bytes = std::env::var("DT_PTY_BENCH_MB")
        .ok()
        .and_then(|value| value.parse().ok())
        .unwrap_or(10);
    let path = data_file(mega_bytes);
    let counter = Arc::new(Counter::default());
    let started = Instant::now();
    let session = PtySession::spawn(
        SpawnConfig {
            cols: 120,
            rows: 40,
            command: Some(CommandSpec::new(
                "cmd.exe",
                ["/c".to_owned(), format!("type \"{}\"", path.display())],
            )),
            cwd: None,
            env: Vec::new(),
        },
        counter.clone(),
    )
    .unwrap();
    let mut exited = counter.exited.lock().unwrap();
    while !*exited {
        let (guard, timeout) = counter
            .changed
            .wait_timeout(exited, Duration::from_mins(15))
            .unwrap();
        exited = guard;
        assert!(!timeout.timed_out(), "type did not finish in 900 s");
    }
    drop(exited);
    let seconds = started.elapsed().as_secs_f64();
    let bytes = counter.bytes.load(Ordering::Relaxed);
    let reads = counter.reads.load(Ordering::Relaxed).max(1);
    #[allow(clippy::cast_precision_loss, reason = "a printed figure")]
    let report = format!(
        "{{\"file_mb\":{mega_bytes},\"seconds\":{seconds:.3},\"file_mb_s\":{:.2},\"pty_bytes\":{bytes},\"pty_mb_s\":{:.2},\"reads\":{reads},\"mean_read\":{},\"largest_read\":{}}}",
        mega_bytes as f64 / seconds,
        bytes as f64 / 1_048_576.0 / seconds,
        bytes / reads,
        counter.largest.load(Ordering::Relaxed),
    );
    println!("{report}");
    let _ = session.shutdown();
    let _ = std::fs::remove_file(path);
}
