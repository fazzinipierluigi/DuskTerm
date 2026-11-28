//! `duskterm bench-pty`: PTY output throughput with no window, for the benchmark kit
//! (feature `bench-telemetry` only).
//!
//! It runs a command that prints a file through the same PTY session the panes use (`ConPTY` on
//! Windows) and prints one JSON line on stdout. Comparing it with the in-app `cat` tells the
//! pseudo console's own cost (conhost, `cmd`'s `type`) apart from `DuskTerm`'s UI:
//!
//! - `--writer type`: `cmd /c type <file>` (`cat` elsewhere), what the in-app benchmark runs.
//! - `--writer bulk`: the whole file in one write to the console (PowerShell on Windows), to
//!   tell `type`'s small writes apart from conhost.
//! - `--sink null`: bytes are only counted. `--sink parse`: they go through the pane's bridge
//!   into a terminal grid with scrollback, as in a pane, with no frame ever drawn.
//!
//! `stream_s` runs from the read that passes the first 4 KiB to the last read, so the start of
//! `cmd` or PowerShell is left out; `file_mb_s` is the file size over it.

use crate::bridge::TerminalBridge;
use anyhow::{Context as _, bail};
use dt_pty::{CommandSpec, PtySession, PtySink, SpawnConfig};
use dt_term::{Terminal, TerminalConfig};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

const COLS: u16 = 120;
const ROWS: u16 = 40;
const TIMEOUT: Duration = Duration::from_secs(600);
/// The cursor position request conhost sends at start (`PSEUDOCONSOLE_INHERIT_CURSOR`); it
/// waits for the answer before the child's output flows.
const CURSOR_REQUEST: &[u8] = b"\x1b[6n";
/// The stream starts at the read that passes this many bytes: conhost's own first sequences
/// (screen clear, title, cursor request) come before the child runs and are much smaller.
const STREAM_START: u64 = 4096;

type Writer = Box<dyn Fn(Vec<u8>) + Send + Sync>;

/// Counts what arrives and passes it to the terminal bridge when parsing is on.
struct Probe {
    bridge: Option<Arc<TerminalBridge>>,
    reply: Mutex<Option<Writer>>,
    pending_reply: Mutex<bool>,
    started: Instant,
    first_ns: AtomicU64,
    last_ns: AtomicU64,
    bytes: AtomicU64,
    reads: AtomicU64,
    max_read: AtomicU64,
    sink_ns: AtomicU64,
    exited: Mutex<Option<Option<i32>>>,
    changed: Condvar,
}

fn nanos(duration: Duration) -> u64 {
    u64::try_from(duration.as_nanos()).unwrap_or(u64::MAX)
}

impl Probe {
    fn answer_cursor_request(&self) {
        if let Ok(reply) = self.reply.lock() {
            if let Some(reply) = reply.as_ref() {
                reply(b"\x1b[1;1R".to_vec());
            } else if let Ok(mut pending) = self.pending_reply.lock() {
                *pending = true;
            }
        }
    }

    fn set_reply(&self, writer: Writer) {
        if self
            .pending_reply
            .lock()
            .is_ok_and(|mut pending| std::mem::take(&mut *pending))
        {
            writer(b"\x1b[1;1R".to_vec());
        }
        if let Ok(mut slot) = self.reply.lock() {
            *slot = Some(writer);
        }
    }
}

impl PtySink for Probe {
    fn output(&self, bytes: &[u8]) {
        let begin = Instant::now();
        let length = bytes.len() as u64;
        let before = self.bytes.fetch_add(length, Ordering::Relaxed);
        if before < STREAM_START && before + length >= STREAM_START {
            self.first_ns
                .store(nanos(begin - self.started), Ordering::Relaxed);
        }
        self.reads.fetch_add(1, Ordering::Relaxed);
        self.max_read.fetch_max(length, Ordering::Relaxed);
        match &self.bridge {
            Some(bridge) => bridge.output(bytes),
            None if bytes
                .windows(CURSOR_REQUEST.len())
                .any(|window| window == CURSOR_REQUEST) =>
            {
                self.answer_cursor_request();
            }
            None => {}
        }
        let end = Instant::now();
        self.sink_ns
            .fetch_add(nanos(end - begin), Ordering::Relaxed);
        self.last_ns
            .store(nanos(end - self.started), Ordering::Relaxed);
    }

    fn exited(&self, code: Option<i32>) {
        if let Ok(mut exited) = self.exited.lock() {
            *exited = Some(code);
        }
        self.changed.notify_all();
    }
}

fn command(writer: &str, file: &str) -> anyhow::Result<CommandSpec> {
    command_for(writer, file, cfg!(windows))
}

fn command_for(writer: &str, file: &str, windows: bool) -> anyhow::Result<CommandSpec> {
    Ok(match (writer, windows) {
        ("type", true) => CommandSpec::new(
            "cmd.exe",
            ["/c".to_owned(), "type".to_owned(), file.to_owned()],
        ),
        ("bulk", true) => CommandSpec::new(
            "powershell.exe",
            [
                "-NoProfile".to_owned(),
                "-NonInteractive".to_owned(),
                "-Command".to_owned(),
                format!(
                    "$b=[IO.File]::ReadAllBytes('{}'); $o=[Console]::OpenStandardOutput(); $o.Write($b,0,$b.Length); $o.Flush()",
                    file.replace('\'', "''")
                ),
            ],
        ),
        ("type" | "bulk", false) => CommandSpec::new("cat", [file.to_owned()]),
        _ => bail!("--writer must be type or bulk"),
    })
}

#[allow(clippy::cast_precision_loss, reason = "printed figures")]
fn report(probe: &Probe, writer: &str, sink: &str, file_bytes: u64, code: Option<i32>) -> String {
    let total = probe.started.elapsed().as_secs_f64();
    let first = probe.first_ns.load(Ordering::Relaxed) as f64 / 1e9;
    let last = probe.last_ns.load(Ordering::Relaxed) as f64 / 1e9;
    let bytes = probe.bytes.load(Ordering::Relaxed);
    // Without output (Wine's ConPTY) the rates are 0 rather than huge.
    let stream = if bytes < STREAM_START {
        0.0
    } else {
        (last - first).max(1e-6)
    };
    let rate = |count: u64| {
        if stream > 0.0 {
            count as f64 / 1_048_576.0 / stream
        } else {
            0.0
        }
    };
    let reads = probe.reads.load(Ordering::Relaxed);
    let code = code.map_or_else(|| "null".to_owned(), |code| code.to_string());
    format!(
        "{{\"event\":\"bench_pty\",\"os\":\"{}\",\"writer\":\"{writer}\",\"sink\":\"{sink}\",\"exit_code\":{code},\"file_bytes\":{file_bytes},\"total_s\":{total:.3},\"first_byte_s\":{first:.3},\"stream_s\":{stream:.3},\"file_mb_s\":{:.2},\"pty_bytes\":{bytes},\"pty_mb_s\":{:.2},\"reads\":{reads},\"mean_read\":{},\"max_read\":{},\"sink_ms\":{:.1},\"conpty\":{}}}",
        std::env::consts::OS,
        rate(file_bytes),
        rate(bytes),
        bytes / reads.max(1),
        probe.max_read.load(Ordering::Relaxed),
        probe.sink_ns.load(Ordering::Relaxed) as f64 / 1e6,
        crate::telemetry::conpty_json(),
    )
}

/// `duskterm bench-pty <file> [--writer type|bulk] [--sink null|parse]`.
///
/// # Errors
/// Bad arguments, a missing file, a PTY that does not start, or a child that runs too long.
pub fn run(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut file, mut writer, mut sink) = (None, "type".to_owned(), "null".to_owned());
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--writer" => writer = args.next().unwrap_or_default(),
            "--sink" => sink = args.next().unwrap_or_default(),
            _ if file.is_none() && !arg.starts_with("--") => file = Some(arg),
            _ => bail!("usage: duskterm bench-pty <file> [--writer type|bulk] [--sink null|parse]"),
        }
    }
    let file = file.context("usage: duskterm bench-pty <file>")?;
    let file_bytes = std::fs::metadata(&file)
        .with_context(|| format!("cannot read {file}"))?
        .len();
    let bridge = match sink.as_str() {
        "null" => None,
        "parse" => {
            let terminal = Arc::new(Mutex::new(Terminal::new(TerminalConfig {
                cols: COLS,
                rows: ROWS,
                scrollback: 10_000,
            })));
            Some(Arc::new(TerminalBridge::new(terminal, || {})))
        }
        _ => bail!("--sink must be null or parse"),
    };
    let probe = Arc::new(Probe {
        bridge: bridge.clone(),
        reply: Mutex::new(None),
        pending_reply: Mutex::new(false),
        started: Instant::now(),
        first_ns: AtomicU64::new(0),
        last_ns: AtomicU64::new(0),
        bytes: AtomicU64::new(0),
        reads: AtomicU64::new(0),
        max_read: AtomicU64::new(0),
        sink_ns: AtomicU64::new(0),
        exited: Mutex::new(None),
        changed: Condvar::new(),
    });
    let session = Arc::new(PtySession::spawn(
        SpawnConfig {
            cols: COLS,
            rows: ROWS,
            command: Some(command(&writer, &file)?),
            cwd: None,
            env: Vec::new(),
        },
        probe.clone(),
    )?);
    let weak = Arc::downgrade(&session);
    let write = move |bytes: Vec<u8>| {
        if let Some(session) = weak.upgrade() {
            session.write(bytes);
        }
    };
    match &bridge {
        Some(bridge) => bridge.set_reply_writer(write),
        None => probe.set_reply(Box::new(write)),
    }
    let code = {
        let deadline = Instant::now() + TIMEOUT;
        let mut exited = probe
            .exited
            .lock()
            .map_err(|_| anyhow::anyhow!("probe lock poisoned"))?;
        loop {
            if let Some(code) = *exited {
                break code;
            }
            let left = deadline.saturating_duration_since(Instant::now());
            if left.is_zero() {
                bail!("the writer did not finish in {} s", TIMEOUT.as_secs());
            }
            exited = probe
                .changed
                .wait_timeout(exited, left)
                .map_err(|_| anyhow::anyhow!("probe lock poisoned"))?
                .0;
        }
    };
    println!("{}", report(&probe, &writer, &sink, file_bytes, code));
    if let Ok(session) = Arc::try_unwrap(session) {
        let _ = session.shutdown();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::command_for;

    #[test]
    fn type_writer_passes_path_as_own_arg() -> anyhow::Result<()> {
        let spec = command_for("type", "C:\\a b\\f.txt", true)?;
        assert_eq!(spec.program, "cmd.exe");
        assert_eq!(spec.args, ["/c", "type", "C:\\a b\\f.txt"]);
        Ok(())
    }
}
