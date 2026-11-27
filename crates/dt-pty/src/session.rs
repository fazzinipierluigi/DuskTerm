//! PTY session with dedicated I/O threads.

use crate::shell::{CommandSpec, detect_default_shell};
use portable_pty::{Child, ChildKiller, CommandBuilder, MasterPty, PtySize, native_pty_system};
use std::io::{Read, Write};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};
use thiserror::Error;

const READ_BUFFER: usize = 64 * 1024;
const MAX_QUEUED_WRITE_BYTES: usize = 16 * 1024 * 1024;
const DRAIN_AFTER_EXIT: Duration = Duration::from_millis(200);
const SHUTDOWN_TIMEOUT: Duration = Duration::from_secs(2);

/// Why a session could not start.
#[derive(Debug, Error)]
pub enum PtyError {
    #[error("failed to open PTY: {0}")]
    Open(String),
    #[error("failed to start {program}: {message}")]
    Spawn { program: String, message: String },
    #[error("failed to install shell integration: {0}")]
    Integration(String),
    #[error("failed to start PTY thread: {0}")]
    Thread(#[from] std::io::Error),
}

/// Receives output on the reader thread. Blocking here applies backpressure.
pub trait PtySink: Send + Sync + 'static {
    fn output(&self, bytes: &[u8]);
    fn exited(&self, code: Option<i32>);
}

impl<T: PtySink + ?Sized> PtySink for Arc<T> {
    fn output(&self, bytes: &[u8]) {
        (**self).output(bytes);
    }

    fn exited(&self, code: Option<i32>) {
        (**self).exited(code);
    }
}

/// A terminal byte stream: a local PTY or a remote connection.
pub trait TerminalBackend: Send + Sync {
    fn write(&self, bytes: Vec<u8>);
    fn resize(&self, cols: u16, rows: u16);
}

impl TerminalBackend for PtySession {
    fn write(&self, bytes: Vec<u8>) {
        Self::write(self, bytes);
    }

    fn resize(&self, cols: u16, rows: u16) {
        Self::resize(self, cols, rows);
    }
}

/// How to start a session.
#[derive(Clone, Debug)]
pub struct SpawnConfig {
    pub cols: u16,
    pub rows: u16,
    pub command: Option<CommandSpec>,
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
}

/// Forwards to the real sink until the session is dropped.
///
/// A descendant can keep the PTY open after the session ends, which leaves the reader blocked.
/// Detaching lets the terminal and its scrollback be freed in that case.
struct DetachableSink {
    sink: Mutex<Option<Arc<dyn PtySink>>>,
}

impl DetachableSink {
    fn current(&self) -> Option<Arc<dyn PtySink>> {
        self.sink.lock().ok().and_then(|sink| sink.clone())
    }

    fn detach(&self) {
        let released = self.sink.lock().ok().and_then(|mut sink| sink.take());
        drop(released);
    }
}

impl PtySink for DetachableSink {
    fn output(&self, bytes: &[u8]) {
        if let Some(sink) = self.current() {
            sink.output(bytes);
        }
    }

    fn exited(&self, code: Option<i32>) {
        if let Some(sink) = self.current() {
            sink.exited(code);
        }
    }
}

/// Signals the child once when the session ends.
///
/// The reader thread keeps a duplicate of the PTY master, so closing the master alone never hangs up.
struct ChildGuard {
    killer: Mutex<Box<dyn ChildKiller + Send + Sync>>,
    /// Set once the child was reaped or signaled, so a reused process id is never signaled.
    finished: Arc<AtomicBool>,
    sink: Arc<DetachableSink>,
}

impl ChildGuard {
    fn hang_up(&self) {
        if !self.finished.swap(true, Ordering::AcqRel)
            && let Ok(mut killer) = self.killer.lock()
        {
            let _ = killer.kill();
        }
    }
}

impl Drop for ChildGuard {
    fn drop(&mut self) {
        self.hang_up();
        self.sink.detach();
    }
}

/// A running child process attached to a PTY.
pub struct PtySession {
    master: Mutex<Box<dyn MasterPty + Send>>,
    input: Sender<Vec<u8>>,
    queued: Arc<AtomicUsize>,
    child: ChildGuard,
    reader: JoinHandle<()>,
    writer: JoinHandle<()>,
    waiter: JoinHandle<()>,
    reader_done: Arc<AtomicBool>,
    pid: Option<u32>,
}

fn size(cols: u16, rows: u16) -> PtySize {
    PtySize {
        rows: rows.max(1),
        cols: cols.max(1),
        pixel_width: 0,
        pixel_height: 0,
    }
}

fn build_command(config: &SpawnConfig) -> CommandBuilder {
    let spec = config.command.clone().unwrap_or_else(detect_default_shell);
    let mut command = CommandBuilder::new(&spec.program);
    command.args(&spec.args);
    for key in &spec.env_remove {
        command.env_remove(key);
    }
    command.env("TERM", "xterm-256color");
    command.env("COLORTERM", "truecolor");
    command.env("TERM_PROGRAM", "DuskTerm");
    command.env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
    for (key, value) in spec.env.iter().chain(&config.env) {
        command.env(key, value);
    }
    if let Some(cwd) = &config.cwd {
        command.cwd(cwd);
    } else if let Ok(current) = std::env::current_dir().map(PathBuf::into_os_string)
        && current != "/"
    {
        command.cwd(current);
    } else if let Some(home) = std::env::var_os("HOME").or_else(|| std::env::var_os("USERPROFILE"))
    {
        command.cwd(home);
    }
    command
}

/// Reads `reader` until it ends and hands each chunk to `sink`: the PTY reader thread's loop.
///
/// It waits for nothing but the next read and the sink, so the sink alone sets the
/// backpressure. Each read asks for up to 64 KiB.
pub fn pump(mut reader: impl Read, sink: &dyn PtySink) {
    let mut buffer = vec![0; READ_BUFFER];
    loop {
        match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => sink.output(&buffer[..count]),
        }
    }
}

fn writer_loop(mut output: Box<dyn Write + Send>, input: &Receiver<Vec<u8>>, queued: &AtomicUsize) {
    while let Ok(bytes) = input.recv() {
        queued.fetch_sub(bytes.len(), Ordering::AcqRel);
        if output
            .write_all(&bytes)
            .and_then(|()| output.flush())
            .is_err()
        {
            break;
        }
    }
}

fn waiter_loop(
    child: &mut (dyn Child + Send + Sync),
    finished: &AtomicBool,
    done: &AtomicBool,
    sink: &dyn PtySink,
) {
    let code = child
        .wait()
        .ok()
        .and_then(|status| i32::try_from(status.exit_code()).ok());
    finished.store(true, Ordering::Release);
    let deadline = Instant::now() + DRAIN_AFTER_EXIT;
    while !done.load(Ordering::Acquire) && Instant::now() < deadline {
        std::thread::sleep(Duration::from_millis(2));
    }
    sink.exited(code);
}

impl PtySession {
    /// Starts the command and its I/O threads.
    ///
    /// # Errors
    /// Returns [`PtyError`] if the PTY, the child or a thread cannot start.
    #[allow(
        clippy::needless_pass_by_value,
        reason = "a session takes ownership of its configuration"
    )]
    pub fn spawn(config: SpawnConfig, sink: impl PtySink) -> Result<Self, PtyError> {
        let pair = native_pty_system()
            .openpty(size(config.cols, config.rows))
            .map_err(|error| PtyError::Open(error.to_string()))?;
        let mut command = build_command(&config);
        if let Some(spec) = &config.command {
            crate::limits::before_resume(&mut command, &spec.limits);
        }
        let program = command
            .get_argv()
            .first()
            .map_or_else(String::new, |arg| arg.to_string_lossy().into_owned());
        let child = pair
            .slave
            .spawn_command(command)
            .map_err(|error| PtyError::Spawn {
                program,
                message: error.to_string(),
            })?;
        drop(pair.slave);
        let pid = child.process_id();
        let killer = child.clone_killer();
        let read = pair
            .master
            .try_clone_reader()
            .map_err(|error| PtyError::Open(error.to_string()))?;
        let write = pair
            .master
            .take_writer()
            .map_err(|error| PtyError::Open(error.to_string()))?;

        let inner: Arc<dyn PtySink> = Arc::new(sink);
        let detachable = Arc::new(DetachableSink {
            sink: Mutex::new(Some(inner)),
        });
        let sink: Arc<dyn PtySink> = detachable.clone();
        let reader_done = Arc::new(AtomicBool::new(false));
        let (reader_sink, done) = (sink.clone(), reader_done.clone());
        let reader = std::thread::Builder::new()
            .name("dt-pty-reader".into())
            .spawn(move || {
                pump(read, &*reader_sink);
                done.store(true, Ordering::Release);
            })?;
        let (input, pending) = channel();
        let queued = Arc::new(AtomicUsize::new(0));
        let writer_queue = queued.clone();
        let writer = std::thread::Builder::new()
            .name("dt-pty-writer".into())
            .spawn(move || writer_loop(write, &pending, &writer_queue))?;
        let done = reader_done.clone();
        let mut child = child;
        let finished = Arc::new(AtomicBool::new(false));
        let child_finished = finished.clone();
        let waiter = std::thread::Builder::new()
            .name("dt-pty-waiter".into())
            .spawn(move || waiter_loop(&mut *child, &child_finished, &done, &*sink))?;
        Ok(Self {
            master: Mutex::new(pair.master),
            input,
            queued,
            child: ChildGuard {
                killer: Mutex::new(killer),
                finished,
                sink: detachable,
            },
            reader,
            writer,
            waiter,
            reader_done,
            pid,
        })
    }

    /// The started process's id, for its CPU and memory figures.
    #[must_use]
    pub const fn process_id(&self) -> Option<u32> {
        self.pid
    }

    /// Queues bytes for the child and never blocks the caller.
    pub fn write(&self, bytes: Vec<u8>) {
        let length = bytes.len();
        if self.queued.fetch_add(length, Ordering::AcqRel) + length > MAX_QUEUED_WRITE_BYTES {
            self.queued.fetch_sub(length, Ordering::AcqRel);
            tracing::warn!(
                length,
                "dropping PTY input because the child is not reading"
            );
            return;
        }
        if self.input.send(bytes).is_err() {
            self.queued.fetch_sub(length, Ordering::AcqRel);
        }
    }

    /// Resizes the PTY.
    pub fn resize(&self, cols: u16, rows: u16) {
        if let Ok(master) = self.master.lock()
            && let Err(error) = master.resize(size(cols, rows))
        {
            tracing::warn!(%error, "failed to resize PTY");
        }
    }

    /// Stops the child and threads. Returns whether all threads ended in time.
    #[must_use = "false means a descendant still holds the PTY open"]
    pub fn shutdown(self) -> bool {
        let Self {
            master,
            input,
            queued: _,
            child,
            reader,
            writer,
            waiter,
            reader_done,
            pid: _,
        } = self;
        child.hang_up();
        drop(input);
        drop(master);
        let deadline = Instant::now() + SHUTDOWN_TIMEOUT;
        let threads = [reader, writer, waiter];
        while Instant::now() < deadline && !threads.iter().all(JoinHandle::is_finished) {
            std::thread::sleep(Duration::from_millis(2));
        }
        let finished = threads.iter().all(JoinHandle::is_finished);
        if finished {
            for thread in threads {
                let _ = thread.join();
            }
        }
        finished && reader_done.load(Ordering::Acquire)
    }
}
