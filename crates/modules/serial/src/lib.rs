//! `DuskTerm` serial module.

use dt_pty::{PtySink, TerminalBackend};
use std::fmt::Write as _;
use std::io::ErrorKind;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::time::Duration;
use thiserror::Error;

const ROW: usize = 16;
const POLL: Duration = Duration::from_millis(50);

/// Serial failure.
#[derive(Debug, Error)]
pub enum SerialError {
    #[error("could not open the serial port: {0}")]
    Open(String),
    #[error("could not start the serial thread: {0}")]
    Thread(#[from] std::io::Error),
}

/// What the Enter key sends.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NewlineMode {
    #[default]
    Cr,
    Lf,
    CrLf,
}

/// How received bytes are shown.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum OutputMode {
    #[default]
    Text,
    Hexdump,
}

/// Applies the newline mode to user input.
#[must_use]
pub fn encode_input(bytes: &[u8], mode: NewlineMode) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        if byte == b'\r' {
            match mode {
                NewlineMode::Cr => out.push(b'\r'),
                NewlineMode::Lf => out.push(b'\n'),
                NewlineMode::CrLf => out.extend_from_slice(b"\r\n"),
            }
        } else {
            out.push(byte);
        }
    }
    out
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
    pub newline: NewlineMode,
    pub output: OutputMode,
    pub timestamps: bool,
}

/// An open serial port. Dropping it stops its threads.
pub struct SerialSession {
    input: Sender<Vec<u8>>,
    newline: NewlineMode,
    stop: Arc<AtomicBool>,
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

impl SerialSession {
    /// Opens the port.
    ///
    /// # Errors
    /// Returns an error if the port cannot be opened.
    pub fn open(config: &SerialConfig, sink: impl PtySink) -> Result<Self, SerialError> {
        let mut port = serial2::SerialPort::open(&config.path, config.baud)
            .map_err(|error| SerialError::Open(error.to_string()))?;
        port.set_read_timeout(POLL)
            .map_err(|error| SerialError::Open(error.to_string()))?;
        let port = Arc::new(port);
        let (reader, writer) = (port.clone(), port);
        let stop = Arc::new(AtomicBool::new(false));
        let stopped = stop.clone();
        let mut decoder = SerialDecoder::new(config.output, config.timestamps);
        std::thread::Builder::new()
            .name("dt-serial-reader".into())
            .spawn(move || {
                let mut buffer = vec![0; 4096];
                while !stopped.load(Ordering::Acquire) {
                    match reader.read(&mut buffer) {
                        Ok(0) => break,
                        Ok(count) => {
                            let out = decoder.decode(&buffer[..count], &clock());
                            if !out.is_empty() {
                                sink.output(&out);
                            }
                        }
                        Err(error) if error.kind() == ErrorKind::TimedOut => {}
                        Err(_) => break,
                    }
                }
                let rest = decoder.flush();
                if !rest.is_empty() {
                    sink.output(&rest);
                }
                sink.exited(None);
            })?;
        let (input, pending) = channel::<Vec<u8>>();
        std::thread::Builder::new()
            .name("dt-serial-writer".into())
            .spawn(move || {
                while let Ok(bytes) = pending.recv() {
                    if writer.write_all(&bytes).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            input,
            newline: config.newline,
            stop,
        })
    }
}

impl TerminalBackend for SerialSession {
    fn write(&self, bytes: Vec<u8>) {
        let _ = self.input.send(encode_input(&bytes, self.newline));
    }

    fn resize(&self, _: u16, _: u16) {}
}

impl Drop for SerialSession {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}
