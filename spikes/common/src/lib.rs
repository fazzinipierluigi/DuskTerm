//! Shared PTY session and benchmark probe for GUI spikes.

use portable_pty::{CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::fs::{File, OpenOptions};
use std::io::{Read, Write};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Instant;
pub use term_core::Terminal;

pub const HISTORY_LINES: usize = 10_000;

struct ProbeState {
    file: Mutex<File>,
    start: Instant,
    ready: AtomicBool,
    next_id: AtomicU64,
    /// Input time in ns plus one, or zero when no input awaits its echo.
    awaiting_echo: AtomicU64,
    /// Input-to-echo delay in ns plus one, or zero when no echo awaits a frame.
    echo_ns: AtomicU64,
}

fn probe() -> Option<&'static ProbeState> {
    static PROBE: OnceLock<Option<ProbeState>> = OnceLock::new();
    PROBE
        .get_or_init(|| {
            let path = std::env::var_os("DT_PROBE_FILE")?;
            let file = OpenOptions::new().create(true).append(true).open(path).ok()?;
            Some(ProbeState {
                file: Mutex::new(file),
                start: Instant::now(),
                ready: AtomicBool::new(false),
                next_id: AtomicU64::new(1),
                awaiting_echo: AtomicU64::new(0),
                echo_ns: AtomicU64::new(0),
            })
        })
        .as_ref()
}

fn emit(state: &ProbeState, kind: &str, id: Option<u64>) {
    let t_ns = state.start.elapsed().as_nanos();
    let pid = std::process::id();
    let line = id.map_or_else(
        || {
            if kind == "ready" {
                format!("{{\"event\":\"ready\",\"t_ns\":{t_ns},\"pid\":{pid}}}\n")
            } else {
                format!("{{\"event\":\"{kind}\",\"t_ns\":{t_ns}}}\n")
            }
        },
        |id| format!("{{\"event\":\"{kind}\",\"t_ns\":{t_ns},\"id\":{id}}}\n"),
    );
    if let Ok(mut file) = state.file.lock() {
        let _ = file.write_all(line.as_bytes());
    }
}

/// Records that an input event reached the application.
pub fn probe_input() {
    if let Some(state) = probe() {
        let now = state.start.elapsed().as_nanos() as u64;
        state.awaiting_echo.store(now + 1, Ordering::Release);
        emit(state, "input", Some(state.next_id.fetch_add(1, Ordering::Relaxed)));
    }
}

fn probe_echo() {
    if let Some(state) = probe() {
        let input = state.awaiting_echo.swap(0, Ordering::AcqRel);
        if input != 0 {
            let now = state.start.elapsed().as_nanos() as u64;
            state.echo_ns.store(now.saturating_sub(input - 1) + 1, Ordering::Release);
        }
    }
}

/// Records a frame and its app work: input-to-echo plus paint, excluding vsync wait.
pub fn probe_frame_timed(has_output: bool, paint_start: Instant) {
    if let Some(state) = probe() {
        if has_output && !state.ready.swap(true, Ordering::Relaxed) {
            emit(state, "ready", None);
        }
        let echo = state.echo_ns.swap(0, Ordering::AcqRel);
        if echo == 0 {
            emit(state, "frame", None);
        } else {
            let work = echo - 1 + paint_start.elapsed().as_nanos() as u64;
            let t_ns = state.start.elapsed().as_nanos();
            if let Ok(mut file) = state.file.lock() {
                let _ = writeln!(file, "{{\"event\":\"frame\",\"t_ns\":{t_ns},\"work_ns\":{work}}}");
            }
        }
    }
}

/// Records a built frame. The first frame with PTY content also records `ready`.
pub fn probe_frame(has_output: bool) {
    if let Some(state) = probe() {
        if has_output && !state.ready.swap(true, Ordering::Relaxed) {
            emit(state, "ready", None);
        }
        emit(state, "frame", None);
    }
}

/// Number of synthetic key events requested through `DT_SPIKE_AUTO_INPUT`.
#[must_use]
pub fn auto_input_count() -> usize {
    std::env::var("DT_SPIKE_AUTO_INPUT").ok().and_then(|v| v.parse().ok()).unwrap_or(0)
}

/// A live PTY feeding a shared terminal.
pub struct PtySession {
    pub term: Arc<Mutex<Terminal>>,
    pub has_output: Arc<AtomicBool>,
    pending: Arc<AtomicBool>,
    writer: Box<dyn Write + Send>,
    master: Box<dyn MasterPty + Send>,
}

impl PtySession {
    /// Spawns `$DT_SPIKE_CMD` through `sh -c`, or the user's shell.
    pub fn spawn(cols: u16, rows: u16, notify: impl Fn() + Send + 'static) -> Result<Self, String> {
        Self::spawn_script(cols, rows, std::env::var("DT_SPIKE_CMD").ok(), true, notify)
    }

    /// Spawns `script` through `sh -c`, or the user's shell. Only a session with
    /// `echo_probe` attributes its output to the pending probe input.
    pub fn spawn_script(
        cols: u16,
        rows: u16,
        script: Option<String>,
        echo_probe: bool,
        notify: impl Fn() + Send + 'static,
    ) -> Result<Self, String> {
        let pty = native_pty_system()
            .openpty(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 })
            .map_err(|error| error.to_string())?;
        let mut command = match script {
            Some(script) => {
                #[cfg(windows)]
                let (shell, flag) = ("cmd.exe", "/C");
                #[cfg(not(windows))]
                let (shell, flag) = ("sh", "-c");
                let mut command = CommandBuilder::new(shell);
                command.args([flag, &script]);
                command
            }
            #[cfg(windows)]
            None => CommandBuilder::new(std::env::var("COMSPEC").unwrap_or_else(|_| "cmd.exe".into())),
            #[cfg(not(windows))]
            None => CommandBuilder::new(std::env::var("SHELL").unwrap_or_else(|_| "sh".into())),
        };
        command.env("TERM", "xterm-256color");
        if let Ok(dir) = std::env::current_dir() {
            command.cwd(dir);
        }
        let child = pty.slave.spawn_command(command).map_err(|error| error.to_string())?;
        drop(pty.slave);
        std::mem::forget(child);
        let mut reader = pty.master.try_clone_reader().map_err(|error| error.to_string())?;
        let writer = pty.master.take_writer().map_err(|error| error.to_string())?;
        let term = Arc::new(Mutex::new(Terminal::new(cols, rows, HISTORY_LINES)));
        let has_output = Arc::new(AtomicBool::new(false));
        let pending = Arc::new(AtomicBool::new(false));
        let (shared, seen, flag) = (term.clone(), has_output.clone(), pending.clone());
        std::thread::Builder::new()
            .name("pty-reader".into())
            .spawn(move || {
                let mut buffer = vec![0; 64 * 1024];
                while let Ok(count) = reader.read(&mut buffer) {
                    if count == 0 {
                        break;
                    }
                    if let Ok(mut term) = shared.lock() {
                        term.feed(&buffer[..count]);
                    }
                    if echo_probe {
                        probe_echo();
                    }
                    seen.store(true, Ordering::Relaxed);
                    if !flag.swap(true, Ordering::AcqRel) {
                        notify();
                    }
                }
            })
            .map_err(|error| error.to_string())?;
        Ok(Self { term, has_output, pending, writer, master: pty.master })
    }

    /// Returns the flag a renderer clears just before reading the terminal for a frame.
    #[must_use]
    pub fn frame_gate(&self) -> Arc<AtomicBool> {
        self.pending.clone()
    }

    /// Clears the coalescing flag so the next output notifies the UI again.
    pub fn acknowledge(&self) {
        self.pending.store(false, Ordering::Release);
    }

    pub fn write(&mut self, bytes: &[u8]) {
        let _ = self.writer.write_all(bytes);
        let _ = self.writer.flush();
    }

    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.master.resize(PtySize { rows, cols, pixel_width: 0, pixel_height: 0 });
        if let Ok(mut term) = self.term.lock() {
            term.resize(cols, rows);
        }
    }
}
