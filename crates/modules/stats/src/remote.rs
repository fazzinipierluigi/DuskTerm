//! Remote samples over an SSH exec channel: a POSIX `sh` script prints `/proc` in a loop and
//! [`RemoteReader`] turns the byte stream back into snapshots. Nothing is installed on the
//! server.

use crate::{Snapshot, StatsError, parse_proc};

/// Run as `sh -c "$REMOTE_SCRIPT" dt-stats <seconds>`; over SSH, [`remote_command`] builds
/// that line. It prints `@@dt-stats@@ os <uname -s>`,
/// so lines a shell rc file prints first are skipped; only on Linux it then prints one sample every `$1` seconds (2 when missing), each between
/// `@@dt-stats@@ begin` and `@@dt-stats@@ end` lines. It stops when the channel closes,
/// because the next write fails.
pub const REMOTE_SCRIPT: &str = r#"os=$(uname -s)
printf '@@dt-stats@@ os %s\n' "$os"
[ "$os" = Linux ] || exit 0
interval=${1:-2}
case $interval in ''|*[!0-9]*) interval=2 ;; esac
[ "$interval" -ge 1 ] || interval=1
while :; do
  {
    echo '@@dt-stats@@ begin'
    head -n 1 /proc/stat
    echo '@@dt-stats@@ meminfo'
    cat /proc/meminfo
    echo '@@dt-stats@@ net'
    cat /proc/net/dev
    echo '@@dt-stats@@ df'
    LC_ALL=C df -kP /
    echo '@@dt-stats@@ end'
  } || exit 1
  sleep "$interval" || exit 1
done
"#;

/// The full command for an SSH exec channel. The server hands it to the user's login shell as
/// `$SHELL -c <command>`, so the script is single-quoted for a POSIX shell (each `'` in it
/// becomes `'\''`) and run by `sh`, whatever the login shell is. `exec` leaves no login shell
/// waiting behind it.
#[must_use]
pub fn remote_command(interval_s: u32) -> String {
    let mut command = String::with_capacity(REMOTE_SCRIPT.len() + 64);
    command.push_str("exec sh -c '");
    for c in REMOTE_SCRIPT.chars() {
        if c == '\'' {
            command.push_str("'\\''");
        } else {
            command.push(c);
        }
    }
    command.push_str("' dt-stats ");
    command.push_str(&interval_s.to_string());
    command
}

const MARK: &str = "@@dt-stats@@ ";
const OS_MARK: &str = "@@dt-stats@@ os ";
/// A sample is about 5 KiB; a remote that never prints the end marker is cut here.
const MAX_BUFFER: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum State {
    /// Waiting for the `@@dt-stats@@ os <name>` line; other lines are shell noise.
    Os,
    Linux,
    /// Not Linux: the one error is out, everything else is ignored.
    Done,
}

/// Splits the output of [`REMOTE_SCRIPT`] into snapshots. The input is untrusted: it is parsed
/// without panics and the buffer never grows past 64 KiB.
#[derive(Debug)]
pub struct RemoteReader {
    state: State,
    buf: Vec<u8>,
}

impl Default for RemoteReader {
    fn default() -> Self {
        Self::new()
    }
}

impl RemoteReader {
    /// Allocates nothing until bytes arrive.
    #[must_use]
    pub const fn new() -> Self {
        Self {
            state: State::Os,
            buf: Vec::new(),
        }
    }

    /// Called when the channel ends. A stream that never printed the script's first line, or
    /// that stops after samples, is [`StatsError::Unavailable`]; a non-Linux server already
    /// reported its one error, so it gets nothing more. Reported once.
    pub fn finish(&mut self) -> Option<StatsError> {
        let state = std::mem::replace(&mut self.state, State::Done);
        self.buf = Vec::new();
        (state != State::Done).then_some(StatsError::Unavailable)
    }

    /// Feeds bytes as they come from the channel, in any chunk size, and returns one result
    /// per complete sample. A non-Linux server gives one [`StatsError::NotLinux`], then nothing.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Result<Snapshot, StatsError>> {
        let mut out = Vec::new();
        if self.state == State::Done {
            return out;
        }
        self.buf.extend_from_slice(bytes);
        loop {
            match self.state {
                State::Done => break,
                State::Os => {
                    let Some(nl) = self.buf.iter().position(|b| *b == b'\n') else {
                        break;
                    };
                    let line = String::from_utf8_lossy(trim_cr(&self.buf[..nl]));
                    match os_name(&line) {
                        None => {
                            self.buf.drain(..=nl);
                        }
                        Some("Linux") => {
                            self.state = State::Linux;
                            self.buf.drain(..=nl);
                        }
                        Some(_) => {
                            self.state = State::Done;
                            self.buf = Vec::new();
                            out.push(Err(StatsError::NotLinux));
                        }
                    }
                }
                State::Linux => {
                    let Some(begin) = find_line(&self.buf, 0, "begin") else {
                        // Keep only the last partial line: a marker may still be arriving.
                        if let Some(nl) = self.buf.iter().rposition(|b| *b == b'\n') {
                            self.buf.drain(..=nl);
                        }
                        break;
                    };
                    let Some(end) = find_line(&self.buf, begin.1, "end") else {
                        self.buf.drain(..begin.0);
                        break;
                    };
                    // A sample cut short is followed by a new `begin`: start from the last one.
                    let mut body = begin.1;
                    while let Some(next) = find_line(&self.buf[..end.0], body, "begin") {
                        body = next.1;
                    }
                    out.push(parse_sample(&self.buf[body..end.0]));
                    self.buf.drain(..end.1);
                }
            }
        }
        if self.buf.len() > MAX_BUFFER {
            self.buf = Vec::new();
            out.push(Err(StatsError::TooLarge));
        }
        out
    }
}

/// The OS name in an `@@dt-stats@@ os <name>` line, even when a MOTD without a newline is glued
/// before it. A name that is not one plain word (a `set -x` trace of the `printf`) is noise.
fn os_name(line: &str) -> Option<&str> {
    let at = line.rfind(OS_MARK)?;
    let name = line[at + OS_MARK.len()..].trim();
    (!name.is_empty()
        && name
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'_' | b'-' | b'.')))
    .then_some(name)
}

/// Finds the line `@@dt-stats@@ <name>` at or after `from`, starting a line. Returns the
/// offsets of its first byte and of the byte after its newline.
fn find_line(buf: &[u8], from: usize, name: &str) -> Option<(usize, usize)> {
    let mut start = from;
    while start < buf.len() {
        let rest = buf.get(start..)?;
        let len = rest.iter().position(|b| *b == b'\n')?;
        let line = trim_cr(&rest[..len]);
        if let Some(tail) = line.strip_prefix(MARK.as_bytes())
            && tail == name.as_bytes()
        {
            return Some((start, start + len + 1));
        }
        start += len + 1;
    }
    None
}

fn trim_cr(line: &[u8]) -> &[u8] {
    line.strip_suffix(b"\r").unwrap_or(line)
}

/// One sample's body: the `/proc/stat` line, then the `meminfo`, `net` and `df` sections.
fn parse_sample(body: &[u8]) -> Result<Snapshot, StatsError> {
    const ERR: StatsError = StatsError::Parse("remote sample");
    let text = std::str::from_utf8(body).map_err(|_| ERR)?;
    // Slot 0 is the `/proc/stat` line before the first section marker.
    let mut parts: [Option<&str>; 4] = [None; 4];
    let mut current = 0;
    let mut from = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let Some(name) = line.trim_end().strip_prefix(MARK) else {
            continue;
        };
        parts[current] = Some(&text[from..line_start]);
        current = match name {
            "meminfo" => 1,
            "net" => 2,
            "df" => 3,
            _ => return Err(ERR),
        };
        from = offset;
    }
    parts[current] = Some(&text[from..]);
    match parts {
        [Some(stat), Some(meminfo), Some(net), Some(df)] => parse_proc(stat, meminfo, net, df),
        _ => Err(ERR),
    }
}
