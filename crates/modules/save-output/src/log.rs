//! Continuous output logging: a pane's output written to a text file as it arrives.
//!
//! Escape sequences are removed, text and newlines stay. Carriage returns: CR+LF is one
//! newline, and a lone CR also starts a new line (a progress bar keeps every update as its own
//! line, because a stream already on disk cannot be overwritten). Tabs and UTF-8 text stay; other
//! control characters are dropped. Sequences may be split across writes.

use std::fs::{DirBuilder, OpenOptions};
use std::io::{self, BufWriter, Write};
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

/// Where the escape-sequence scanner is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum State {
    Text,
    /// After ESC.
    Esc,
    /// After ESC and an intermediate byte, such as `ESC ( B`: the final byte ends it.
    EscIntermediate,
    /// Inside CSI (`ESC [`), until a final byte.
    Csi,
    /// Inside a string (OSC, DCS, SOS, PM, APC) up to BEL or ST.
    Str,
    /// ESC inside a string: `\` ends it (ST).
    StrEsc,
}

/// A log file of one pane.
pub struct OutputLog {
    path: PathBuf,
    out: BufWriter<Box<dyn Write + Send>>,
    state: State,
    /// A CR was seen and its line break is not written yet: a following LF joins it.
    pending_cr: bool,
}

impl OutputLog {
    /// Creates `<dir>/<title>-<YYYY-MM-DD_HH-MM-SS>.log` (UTC, title made safe for file
    /// names), and the folder when missing. A name already taken gets a `-2`, `-3` ... suffix.
    ///
    /// # Errors
    /// The folder or the file cannot be created.
    pub fn create(dir: &Path, tab_title: &str, now: SystemTime) -> io::Result<Self> {
        // Logs can hold secrets: owner-only on Unix.
        let mut folder = DirBuilder::new();
        folder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut folder, 0o700);
        folder.create(dir)?;
        let base = format!("{}-{}", safe_title(tab_title), stamp(now));
        for attempt in 1_u32.. {
            let name = if attempt == 1 {
                format!("{base}.log")
            } else {
                format!("{base}-{attempt}.log")
            };
            let path = dir.join(name);
            let mut options = OpenOptions::new();
            options.write(true).create_new(true);
            #[cfg(unix)]
            std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
            match options.open(&path) {
                Ok(file) => return Ok(Self::with_writer(path, Box::new(file))),
                Err(error) if error.kind() == io::ErrorKind::AlreadyExists => {}
                Err(error) => return Err(error),
            }
        }
        unreachable!("the attempt counter does not end")
    }

    /// A log that writes to `out` and reports `path`, for tests of failing disks.
    #[must_use]
    pub fn with_writer(path: PathBuf, out: Box<dyn Write + Send>) -> Self {
        Self {
            path,
            out: BufWriter::new(out),
            state: State::Text,
            pending_cr: false,
        }
    }

    /// Adds output: escape sequences are removed and the text is buffered.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn write(&mut self, bytes: &[u8]) -> io::Result<()> {
        let mut start = 0;
        for (index, &byte) in bytes.iter().enumerate() {
            match self.state {
                State::Text => {
                    if byte == 0x1b {
                        self.out.write_all(&bytes[start..index])?;
                        self.state = State::Esc;
                    } else if keep(byte) && !self.pending_cr {
                        continue;
                    } else {
                        self.out.write_all(&bytes[start..index])?;
                        self.text_byte(byte)?;
                        start = index + 1;
                        continue;
                    }
                }
                State::Esc => self.state = after_esc(byte),
                State::EscIntermediate => {
                    if !(0x20..=0x2f).contains(&byte) {
                        self.state = State::Text;
                    }
                }
                State::Csi => match byte {
                    0x40..=0x7e | 0x18 | 0x1a => self.state = State::Text,
                    0x1b => self.state = State::Esc,
                    _ => {}
                },
                State::Str => match byte {
                    0x07 | 0x18 | 0x1a => self.state = State::Text,
                    0x1b => self.state = State::StrEsc,
                    _ => {}
                },
                State::StrEsc => {
                    // `ESC \` is ST; any other byte starts a new sequence.
                    self.state = if byte == b'\\' {
                        State::Text
                    } else {
                        after_esc(byte)
                    };
                }
            }
            start = index + 1;
        }
        if self.state == State::Text {
            self.out.write_all(&bytes[start..])?;
        }
        Ok(())
    }

    /// One byte of text that needs care: a pending CR, a line break or a dropped control.
    fn text_byte(&mut self, byte: u8) -> io::Result<()> {
        if self.pending_cr {
            self.pending_cr = false;
            self.out.write_all(b"\n")?;
            if byte == b'\n' {
                return Ok(());
            }
        }
        match byte {
            b'\r' => self.pending_cr = true,
            b'\n' => self.out.write_all(b"\n")?,
            _ if keep(byte) => self.out.write_all(&[byte])?,
            _ => {}
        }
        Ok(())
    }

    /// Writes what is buffered to the file.
    ///
    /// # Errors
    /// The file cannot be written.
    pub fn flush(&mut self) -> io::Result<()> {
        self.out.flush()
    }

    /// The log file.
    #[must_use]
    pub fn path(&self) -> &Path {
        &self.path
    }
}

/// The state after `ESC` and `byte`.
const fn after_esc(byte: u8) -> State {
    match byte {
        b'[' => State::Csi,
        b']' | b'P' | b'X' | b'^' | b'_' => State::Str,
        0x20..=0x2f => State::EscIntermediate,
        0x1b => State::Esc,
        _ => State::Text,
    }
}

/// Text bytes written as they are: printable ASCII, tab and every byte of UTF-8 text.
const fn keep(byte: u8) -> bool {
    byte == b'\t' || (byte >= 0x20 && byte != 0x7f)
}

/// A tab title as a file name part: letters, digits, space, `-`, `_` and `.` stay, anything
/// else becomes `_`; no leading dot, at most 64 characters, `terminal` when nothing is left.
fn safe_title(title: &str) -> String {
    let safe: String = title
        .trim()
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.') {
                c
            } else {
                '_'
            }
        })
        .take(64)
        .collect();
    let safe = safe.trim_start_matches('.').trim_end();
    if safe.is_empty() {
        "terminal".to_owned()
    } else {
        safe.to_owned()
    }
}

/// `YYYY-MM-DD_HH-MM-SS` in UTC.
fn stamp(time: SystemTime) -> String {
    let secs = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |elapsed| elapsed.as_secs());
    let (days, rest) = (secs / 86_400, secs % 86_400);
    // Civil date from a day count (proleptic Gregorian, days since 1970-01-01).
    let z = i64::try_from(days).unwrap_or(0) + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + i64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}_{:02}-{:02}-{:02}",
        rest / 3600,
        rest % 3600 / 60,
        rest % 60
    )
}
