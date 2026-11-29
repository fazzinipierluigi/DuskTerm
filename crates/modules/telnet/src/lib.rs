//! `DuskTerm` telnet module. Telnet is unencrypted, so it is meant for trusted networks.

mod module;
pub use module::{ID, MODULE};

use dt_pty::{PtySink, TerminalBackend};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{Shutdown, TcpStream, ToSocketAddrs};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::Duration;
use thiserror::Error;

const IAC: u8 = 255;
const DONT: u8 = 254;
const DO: u8 = 253;
const WONT: u8 = 252;
const WILL: u8 = 251;
const SB: u8 = 250;
const SE: u8 = 240;
const OPT_ECHO: u8 = 1;
const OPT_SGA: u8 = 3;
const OPT_TTYPE: u8 = 24;
const OPT_NAWS: u8 = 31;
const TTYPE_SEND: u8 = 1;
const TTYPE_IS: u8 = 0;
const TERM: &[u8] = b"xterm-256color";
const MAX_SUBNEGOTIATION: usize = 256;
/// Protocol replies waiting for a server that does not read. Beyond this the connection is closed.
const MAX_QUEUED_REPLIES: usize = 1024 * 1024;
const MAX_QUEUED_INPUT: usize = 16 * 1024 * 1024;
const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);

/// Connection failure.
#[derive(Debug, Error)]
pub enum TelnetError {
    #[error("connection failed: {0}")]
    Connect(#[from] std::io::Error),
    #[error("the host name could not be resolved")]
    Resolve,
}

/// Result of processing received bytes.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Filtered {
    /// Bytes for the terminal.
    pub data: Vec<u8>,
    /// Protocol bytes to send back.
    pub replies: Vec<u8>,
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum State {
    Data,
    Command,
    Option(u8),
    Sub,
    SubCommand,
}

/// Incremental Telnet protocol parser.
pub struct TelnetFilter {
    state: State,
    sub: Vec<u8>,
    sub_overflow: bool,
    cols: u16,
    rows: u16,
    naws: bool,
    /// Answered (verb, option) pairs, so a repeated request gets no reply and cannot loop.
    answered: HashSet<(u8, u8)>,
}

fn push_escaped(out: &mut Vec<u8>, byte: u8) {
    out.push(byte);
    if byte == IAC {
        out.push(IAC);
    }
}

/// Doubles IAC bytes in user input.
#[must_use]
pub fn escape_input(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len());
    for &byte in bytes {
        push_escaped(&mut out, byte);
    }
    out
}

impl TelnetFilter {
    #[must_use]
    pub fn new(cols: u16, rows: u16) -> Self {
        Self {
            state: State::Data,
            sub: Vec::new(),
            sub_overflow: false,
            cols,
            rows,
            naws: false,
            answered: HashSet::new(),
        }
    }

    fn window_size(&self) -> Vec<u8> {
        let mut out = vec![IAC, SB, OPT_NAWS];
        for value in [self.cols, self.rows] {
            for byte in value.to_be_bytes() {
                push_escaped(&mut out, byte);
            }
        }
        out.extend_from_slice(&[IAC, SE]);
        out
    }

    /// Records a new size. Returns the bytes to send, if the server asked for it.
    pub fn resize(&mut self, cols: u16, rows: u16) -> Vec<u8> {
        self.cols = cols;
        self.rows = rows;
        if self.naws {
            self.window_size()
        } else {
            Vec::new()
        }
    }

    fn negotiate(&mut self, verb: u8, option: u8, replies: &mut Vec<u8>) {
        if !self.answered.insert((verb, option)) {
            return;
        }
        match verb {
            WILL => {
                let answer = if matches!(option, OPT_ECHO | OPT_SGA) {
                    DO
                } else {
                    DONT
                };
                replies.extend_from_slice(&[IAC, answer, option]);
            }
            DO => {
                let supported = matches!(option, OPT_SGA | OPT_TTYPE | OPT_NAWS);
                replies.extend_from_slice(&[IAC, if supported { WILL } else { WONT }, option]);
                if option == OPT_NAWS {
                    self.naws = true;
                    replies.extend(self.window_size());
                }
            }
            WONT => {
                self.answered.remove(&(WILL, option));
                replies.extend_from_slice(&[IAC, DONT, option]);
            }
            DONT => {
                self.answered.remove(&(DO, option));
                if option == OPT_NAWS {
                    self.naws = false;
                }
                replies.extend_from_slice(&[IAC, WONT, option]);
            }
            _ => {}
        }
    }

    fn finish_sub(&mut self, replies: &mut Vec<u8>) {
        if !self.sub_overflow && self.sub.as_slice() == [OPT_TTYPE, TTYPE_SEND] {
            replies.extend_from_slice(&[IAC, SB, OPT_TTYPE, TTYPE_IS]);
            replies.extend_from_slice(TERM);
            replies.extend_from_slice(&[IAC, SE]);
        }
        self.sub.clear();
        self.sub_overflow = false;
    }

    fn push_sub(&mut self, byte: u8) {
        if self.sub.len() < MAX_SUBNEGOTIATION {
            self.sub.push(byte);
        } else {
            self.sub_overflow = true;
        }
    }

    /// Processes received bytes. Sequences may span several calls.
    pub fn feed(&mut self, bytes: &[u8]) -> Filtered {
        let mut out = Filtered {
            data: Vec::with_capacity(bytes.len()),
            replies: Vec::new(),
        };
        for &byte in bytes {
            self.state = match self.state {
                State::Data if byte == IAC => State::Command,
                State::Data => {
                    out.data.push(byte);
                    State::Data
                }
                State::Command => match byte {
                    IAC => {
                        out.data.push(IAC);
                        State::Data
                    }
                    WILL | WONT | DO | DONT => State::Option(byte),
                    SB => State::Sub,
                    _ => State::Data,
                },
                State::Option(verb) => {
                    self.negotiate(verb, byte, &mut out.replies);
                    State::Data
                }
                State::Sub if byte == IAC => State::SubCommand,
                State::Sub => {
                    self.push_sub(byte);
                    State::Sub
                }
                State::SubCommand => match byte {
                    SE => {
                        self.finish_sub(&mut out.replies);
                        State::Data
                    }
                    IAC => {
                        self.push_sub(IAC);
                        State::Sub
                    }
                    _ => State::Sub,
                },
            };
        }
        out
    }
}

enum Command {
    Write(Vec<u8>),
    Resize(u16, u16),
}

/// A Telnet connection. Dropping it closes the socket.
pub struct TelnetSession {
    commands: Sender<Command>,
    queued: Arc<AtomicUsize>,
    stream: TcpStream,
}

impl TelnetSession {
    /// Connects. Blocks, so call it off the UI thread.
    ///
    /// # Errors
    /// Returns an error if the host cannot be reached.
    pub fn connect(
        host: &str,
        port: u16,
        cols: u16,
        rows: u16,
        sink: impl PtySink,
    ) -> Result<Self, TelnetError> {
        let address = (host, port)
            .to_socket_addrs()?
            .next()
            .ok_or(TelnetError::Resolve)?;
        let stream = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)?;
        stream.set_nodelay(true)?;
        let filter = Arc::new(Mutex::new(TelnetFilter::new(cols, rows)));
        let (commands, pending) = channel::<Command>();
        let queued = Arc::new(AtomicUsize::new(0));
        let reply_queue = queued.clone();
        let write_queue = queued.clone();
        let mut reader = stream.try_clone()?;
        let replies = commands.clone();
        let read_filter = filter.clone();
        std::thread::Builder::new()
            .name("dt-telnet-reader".into())
            .spawn(move || {
                let mut buffer = vec![0; 16 * 1024];
                loop {
                    let count = match reader.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(count) => count,
                    };
                    let Ok(filtered) = read_filter
                        .lock()
                        .map(|mut telnet| telnet.feed(&buffer[..count]))
                    else {
                        break;
                    };
                    if !filtered.replies.is_empty() {
                        let size = filtered.replies.len();
                        if reply_queue.fetch_add(size, Ordering::AcqRel) + size > MAX_QUEUED_REPLIES
                            || replies.send(Command::Write(filtered.replies)).is_err()
                        {
                            tracing::warn!(
                                "closing a telnet server that does not read its replies"
                            );
                            break;
                        }
                    }
                    if !filtered.data.is_empty() {
                        sink.output(&filtered.data);
                    }
                }
                drop(replies);
                let _ = reader.shutdown(Shutdown::Both);
                sink.exited(None);
            })?;
        let mut writer = stream.try_clone()?;
        std::thread::Builder::new()
            .name("dt-telnet-writer".into())
            .spawn(move || {
                while let Ok(command) = pending.recv() {
                    let bytes = match command {
                        Command::Write(bytes) => {
                            write_queue.fetch_sub(bytes.len(), Ordering::AcqRel);
                            bytes
                        }
                        Command::Resize(cols, rows) => match filter.lock() {
                            Ok(mut telnet) => telnet.resize(cols, rows),
                            Err(_) => break,
                        },
                    };
                    if !bytes.is_empty() && writer.write_all(&bytes).is_err() {
                        break;
                    }
                }
            })?;
        Ok(Self {
            commands,
            queued,
            stream,
        })
    }

    /// Queues user input.
    #[allow(clippy::needless_pass_by_value, reason = "matches TerminalBackend")]
    pub fn write(&self, bytes: Vec<u8>) {
        let escaped = escape_input(&bytes);
        let size = escaped.len();
        if self.queued.fetch_add(size, Ordering::AcqRel) + size > MAX_QUEUED_INPUT {
            self.queued.fetch_sub(size, Ordering::AcqRel);
            tracing::warn!(
                size,
                "dropping telnet input because the server is not reading"
            );
            return;
        }
        if self.commands.send(Command::Write(escaped)).is_err() {
            self.queued.fetch_sub(size, Ordering::AcqRel);
        }
    }

    /// Reports a new window size.
    pub fn resize(&self, cols: u16, rows: u16) {
        let _ = self.commands.send(Command::Resize(cols, rows));
    }
}

impl TerminalBackend for TelnetSession {
    fn write(&self, bytes: Vec<u8>) {
        Self::write(self, bytes);
    }

    fn resize(&self, cols: u16, rows: u16) {
        Self::resize(self, cols, rows);
    }
}

impl Drop for TelnetSession {
    fn drop(&mut self) {
        let _ = self.stream.shutdown(Shutdown::Both);
    }
}
