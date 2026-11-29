//! `DuskTerm` serial module.

mod module;
pub use module::{ID, MODULE};

mod input;

pub use input::{
    Fed, InputMode, LineEditor, NewlineConversion, parse_hex_line, replace_newlines, service_line,
};

use dt_pty::{PtySink, TerminalBackend};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant};
use thiserror::Error;

const ROW: usize = 16;
const POLL: Duration = Duration::from_millis(50);
/// Quiet time after output before the readline prompt comes back, as Tabby's debounce.
const SETTLE: Duration = Duration::from_millis(500);

/// Serial failure.
#[derive(Debug, Error)]
pub enum SerialError {
    #[error("could not open the serial port: {0}")]
    Open(String),
    #[error("could not start the serial thread: {0}")]
    Thread(#[from] std::io::Error),
    #[error("invalid hex value: {0}")]
    InvalidHex(String),
}

/// Waits between attempts to reopen a lost port: 1 s, doubling up to 10 s.
#[derive(Clone, Debug, Default)]
pub struct Backoff {
    attempts: u32,
}

impl Backoff {
    const FIRST: Duration = Duration::from_secs(1);
    const MAX: Duration = Duration::from_secs(10);

    #[must_use]
    pub const fn new() -> Self {
        Self { attempts: 0 }
    }

    /// The wait before the next attempt.
    pub fn next_delay(&mut self) -> Duration {
        let delay = Self::FIRST
            .checked_mul(1 << self.attempts.min(4))
            .map_or(Self::MAX, |delay| delay.min(Self::MAX));
        self.attempts = self.attempts.saturating_add(1);
        delay
    }

    /// Starts again from 1 s, after the port opened or a manual reconnect.
    pub const fn reset(&mut self) {
        self.attempts = 0;
    }
}

/// How received bytes are shown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputMode {
    #[default]
    Text,
    Hexdump,
}

/// Formats one hexdump row. Control bytes are shown as dots.
#[must_use]
pub fn hexdump_line(offset: u64, bytes: &[u8]) -> String {
    let mut line = format!("{offset:08x}  ");
    for index in 0..ROW {
        match bytes.get(index) {
            Some(byte) => {
                let _ = write!(line, "{byte:02x} ");
            }
            None => line.push_str("   "),
        }
    }
    line.push_str(" |");
    line.extend(bytes.iter().map(|&byte| {
        if byte.is_ascii_graphic() || byte == b' ' {
            char::from(byte)
        } else {
            '.'
        }
    }));
    line.push('|');
    line
}

/// Turns received bytes into terminal output.
pub struct SerialDecoder {
    mode: OutputMode,
    timestamps: bool,
    line_start: bool,
    last_cr: bool,
    row: Vec<u8>,
    offset: u64,
}

impl SerialDecoder {
    #[must_use]
    pub const fn new(mode: OutputMode, timestamps: bool) -> Self {
        Self {
            mode,
            timestamps,
            line_start: true,
            last_cr: false,
            row: Vec::new(),
            offset: 0,
        }
    }

    fn stamp(&mut self, out: &mut Vec<u8>, now: &str) {
        if self.timestamps && self.line_start {
            out.push(b'[');
            out.extend_from_slice(now.as_bytes());
            out.extend_from_slice(b"] ");
        }
        self.line_start = false;
    }

    fn decode_text(&mut self, bytes: &[u8], now: &str, out: &mut Vec<u8>) {
        for &byte in bytes {
            match byte {
                b'\n' => {
                    if !self.last_cr {
                        out.push(b'\r');
                    }
                    out.push(b'\n');
                    self.line_start = true;
                }
                b'\r' => out.push(b'\r'),
                _ => {
                    self.stamp(out, now);
                    out.push(byte);
                }
            }
            self.last_cr = byte == b'\r';
        }
    }

    fn emit_row(&mut self, count: usize, out: &mut Vec<u8>) {
        let row: Vec<u8> = self.row.drain(..count).collect();
        out.extend_from_slice(hexdump_line(self.offset, &row).as_bytes());
        out.extend_from_slice(b"\r\n");
        self.offset += count as u64;
    }

    /// Converts received bytes. `now` is the timestamp text for new lines.
    pub fn decode(&mut self, bytes: &[u8], now: &str) -> Vec<u8> {
        let mut out = Vec::with_capacity(bytes.len() + 16);
        match self.mode {
            OutputMode::Text => self.decode_text(bytes, now, &mut out),
            OutputMode::Hexdump => {
                self.row.extend_from_slice(bytes);
                while self.row.len() >= ROW {
                    self.emit_row(ROW, &mut out);
                }
            }
        }
        out
    }

    /// Emits a partial hexdump row.
    pub fn flush(&mut self) -> Vec<u8> {
        let mut out = Vec::new();
        if !self.row.is_empty() {
            self.emit_row(self.row.len(), &mut out);
        }
        out
    }
}

/// How to open a port.
#[derive(Clone, Debug)]
pub struct SerialConfig {
    pub path: String,
    pub baud: u32,
    pub input: InputMode,
    /// Applied to what is sent, as Tabby's `inputNewlines`.
    pub input_newlines: NewlineConversion,
    pub output: OutputMode,
    /// Applied to what is received, as Tabby's `outputNewlines`.
    pub output_newlines: NewlineConversion,
    pub timestamps: bool,
}

/// A line editor shared by the port sessions of one pane, so it survives a reconnect.
pub type SharedEditor = Arc<Mutex<LineEditor>>;

/// An open serial port. Dropping it stops its threads.
pub struct SerialSession {
    input: Sender<Vec<u8>>,
    input_newlines: NewlineConversion,
    editor: SharedEditor,
    sink: Arc<dyn PtySink>,
    stop: Arc<AtomicBool>,
    /// Cleared once the port is lost, so typed lines are held instead of dropped.
    open: Arc<AtomicBool>,
}

fn clock() -> String {
    let seconds = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    format!(
        "{:02}:{:02}:{:02} UTC",
        seconds / 3600 % 24,
        seconds / 60 % 60,
        seconds % 60
    )
}

/// Shows received bytes: clears the readline prompt first, then converts and decodes them.
fn show_output(
    editor: &SharedEditor,
    decoder: &mut SerialDecoder,
    newlines: NewlineConversion,
    bytes: &[u8],
    sink: &dyn PtySink,
) {
    let shown = if newlines == NewlineConversion::None {
        decoder.decode(bytes, &clock())
    } else {
        decoder.decode(&replace_newlines(bytes, newlines), &clock())
    };
    let mut out = editor
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .before_output();
    if out.is_empty() {
        out = shown;
    } else {
        out.extend(shown);
    }
    // Outside the lock: a login script answers output by writing through the editor.
    if !out.is_empty() {
        sink.output(&out);
    }
}

/// On a quiet port: the partial hexdump row, then the prompt once output has settled.
fn settle(editor: &SharedEditor, decoder: &mut SerialDecoder, quiet: Duration, sink: &dyn PtySink) {
    let mut out = decoder.flush();
    {
        let mut editor = editor.lock().unwrap_or_else(PoisonError::into_inner);
        if !out.is_empty() {
            out.splice(0..0, editor.before_output());
        }
        if quiet >= SETTLE {
            out.extend(editor.after_output());
        }
    }
    if !out.is_empty() {
        sink.output(&out);
    }
}

impl SerialSession {
    /// Opens the port with a new line editor.
    ///
    /// # Errors
    /// Returns an error if the port cannot be opened.
    pub fn open(config: &SerialConfig, sink: impl PtySink) -> Result<Self, SerialError> {
        let editor = Arc::new(Mutex::new(LineEditor::new(config.input)));
        Self::open_with_editor(config, editor, sink)
    }

    /// Opens the port with a line editor that outlives this session.
    ///
    /// # Errors
    /// Returns an error if the port cannot be opened.
    pub fn open_with_editor(
        config: &SerialConfig,
        editor: SharedEditor,
        sink: impl PtySink,
    ) -> Result<Self, SerialError> {
        let mut port = serial2::SerialPort::open(&config.path, config.baud)
            .map_err(|error| SerialError::Open(error.to_string()))?;
        port.set_read_timeout(POLL)
            .map_err(|error| SerialError::Open(error.to_string()))?;
        let port = Arc::new(port);
        let (reader, writer) = (port.clone(), port);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let open = Arc::new(AtomicBool::new(true));
        let (reader_open, writer_open) = (open.clone(), open.clone());
        let sink: Arc<dyn PtySink> = Arc::new(sink);
        let mut decoder = SerialDecoder::new(config.output, config.timestamps);
        let output_newlines = config.output_newlines;
        let (reader_editor, reader_sink) = (editor.clone(), sink.clone());
        std::thread::Builder::new()
            .name("dt-serial-reader".into())
            .spawn(move || {
                let mut buffer = vec![0; 4096];
                let mut last_output = Instant::now();
                while !stopped.load(Ordering::Acquire) {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            show_output(
                                &reader_editor,
                                &mut decoder,
                                output_newlines,
                                &buffer[..count],
                                &*reader_sink,
                            );
                            last_output = Instant::now();
                        }
                        Err(error) if error.kind() == ErrorKind::TimedOut => settle(
                            &reader_editor,
                            &mut decoder,
                            last_output.elapsed(),
                            &*reader_sink,
                        ),
                        Err(_) => break,
                    }
                }
                reader_open.store(false, Ordering::Release);
                // Stopped by the app (closed or replaced by a reconnect): not an end of the
                // connection, and the pane may already show the next one.
                if stopped.load(Ordering::Acquire) {
                    return;
                }
                let rest = decoder.flush();
                if !rest.is_empty() {
                    reader_sink.output(&rest);
                }
                reader_sink.exited(None);
            })?;
        let (input, pending) = channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name("dt-serial-writer".into())
            .spawn(move || {
                while let Ok(bytes) = pending.recv() {
                    if writer.write_all(&bytes).is_err() {
                        writer_open.store(false, Ordering::Release);
                        break;
                    }
                }
            })?;
        Ok(Self {
            input,
            input_newlines: config.input_newlines,
            editor,
            sink,
            stop,
            open,
        })
    }
}

impl TerminalBackend for SerialSession {
    fn write(&self, bytes: Vec<u8>) {
        // Accepted race: a line taken at the instant the port dies reaches the writer after it
        // failed, and that one line is lost. It is never sent twice (see AUTONOMOUS-DECISIONS).
        let fed = {
            let mut editor = self.editor.lock().unwrap_or_else(PoisonError::into_inner);
            if self.open.load(Ordering::Acquire) {
                editor.feed_terminal(&bytes)
            } else {
                // The threads are gone: a line typed now waits for the reopened port.
                editor.feed_offline(&bytes)
            }
        };
        // Outside the lock, as the reader: the sink may write back.
        if !fed.to_screen.is_empty() {
            self.sink.output(&fed.to_screen);
        }
        if !fed.to_port.is_empty() {
            let _ = self
                .input
                .send(replace_newlines(&fed.to_port, self.input_newlines));
        }
    }

    fn resize(&self, _: u16, _: u16) {}
}

impl Drop for SerialSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
