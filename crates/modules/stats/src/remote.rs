//! Remote samples over an SSH exec channel: a POSIX `sh` script prints `/proc` in a loop and
//! [`RemoteReader`] turns the byte stream back into snapshots. Nothing is installed on the
//! server.

use crate::proc::Sources;
use crate::{Needs, Snapshot, StatsError, parse_sources};

/// Run as `sh -c "$REMOTE_SCRIPT" dt-stats <seconds> [<wishes>]`; over SSH,
/// [`remote_command_with`] builds that line. It prints `@@dt-stats@@ os <uname -s>`, so lines a
/// shell rc file prints first are skipped; only on Linux it then prints one sample every `$1`
/// seconds (2 when missing), each between `@@dt-stats@@ begin` and `@@dt-stats@@ end` lines.
/// `$2` lists the sources to read, one letter each (see [`Needs::letters`]); missing or not
/// plain lowercase letters, it is `cmnd`: CPU, memory, network and disk. The `/proc/stat`
/// lines come first, then one `@@dt-stats@@ <section>` line before each other source. It stops
/// when the channel closes, because the next write fails. Every loop is bounded by the files
/// the kernel lists.
pub const REMOTE_SCRIPT: &str = r#"os=$(uname -s)
printf '@@dt-stats@@ os %s\n' "$os"
[ "$os" = Linux ] || exit 0
interval=${1:-2}
case $interval in ''|*[!0-9]*) interval=2 ;; esac
[ "$interval" -ge 1 ] || interval=1
want=${2:-cmnd}
case $want in ''|*[!a-z]*) want=cmnd ;; esac
has() { case $want in *"$1"*) return 0 ;; esac; return 1; }
while :; do
  {
    echo '@@dt-stats@@ begin'
    if has k; then grep '^cpu' /proc/stat; elif has c; then head -n 1 /proc/stat; fi
    if has m; then echo '@@dt-stats@@ meminfo'; cat /proc/meminfo; fi
    if has n; then echo '@@dt-stats@@ net'; cat /proc/net/dev; fi
    if has d; then echo '@@dt-stats@@ df'; LC_ALL=C df -kP /; fi
    if has l; then echo '@@dt-stats@@ loadavg'; cat /proc/loadavg; fi
    if has u; then echo '@@dt-stats@@ uptime'; cat /proc/uptime; fi
    if has i; then
      echo '@@dt-stats@@ diskstats'
      awk '$3 !~ /^(loop|ram|zram|dm-|sr|fd|nbd)/' /proc/diskstats
    fi
    if has t; then
      echo '@@dt-stats@@ thermal'
      for z in /sys/class/thermal/thermal_zone*; do
        [ -r "$z/temp" ] && printf '%s %s\n' "$(cat "$z/type" 2>/dev/null)" "$(cat "$z/temp" 2>/dev/null)"
      done
    fi
    if has b; then
      echo '@@dt-stats@@ battery'
      for p in /sys/class/power_supply/*; do
        [ "$(cat "$p/type" 2>/dev/null)" = Battery ] && cat "$p/capacity" 2>/dev/null
      done
    fi
    echo '@@dt-stats@@ end'
  } || exit 1
  sleep "$interval" || exit 1
done
"#;

/// The full command for an SSH exec channel, reading CPU, memory, network and disk: see
/// [`remote_command_with`].
#[must_use]
pub fn remote_command(interval_s: u32) -> String {
    remote_command_with(interval_s, Needs::BASE)
}

/// The full command for an SSH exec channel, reading only what `needs` names. The server hands
/// it to the user's login shell as `$SHELL -c <command>`, so the script is single-quoted for a
/// POSIX shell (each `'` in it becomes `'\''`) and run by `sh`, whatever the login shell is.
/// `exec` leaves no login shell waiting behind it. The wish list is lowercase letters only, so
/// it needs no quoting.
#[must_use]
pub fn remote_command_with(interval_s: u32, needs: Needs) -> String {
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
    // The script's default is the base set, so its line stays as it was.
    if !needs.is_empty() && needs != Needs::BASE {
        command.push(' ');
        command.push_str(&needs.letters());
    }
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

/// One sample's body: the `/proc/stat` lines, then a section per other source read.
fn parse_sample(body: &[u8]) -> Result<Snapshot, StatsError> {
    const ERR: StatsError = StatsError::Parse("remote sample");
    let text = std::str::from_utf8(body).map_err(|_| ERR)?;
    let mut sources = Sources::default();
    // The `/proc/stat` lines come before the first section marker.
    let mut current: Option<&str> = None;
    let mut from = 0;
    let mut offset = 0;
    for line in text.split_inclusive('\n') {
        let line_start = offset;
        offset += line.len();
        let Some(name) = line.trim_end().strip_prefix(MARK) else {
            continue;
        };
        put(&mut sources, current, &text[from..line_start])?;
        current = Some(name);
        from = offset;
    }
    put(&mut sources, current, &text[from..])?;
    parse_sources(&sources)
}

/// Files the text of one section under its name; the `/proc/stat` lines have none.
fn put<'a>(sources: &mut Sources<'a>, name: Option<&str>, part: &'a str) -> Result<(), StatsError> {
    let slot = match name {
        None => &mut sources.stat,
        Some("meminfo") => &mut sources.meminfo,
        Some("net") => &mut sources.net_dev,
        Some("df") => &mut sources.df,
        Some("loadavg") => &mut sources.loadavg,
        Some("uptime") => &mut sources.uptime,
        Some("diskstats") => &mut sources.diskstats,
        Some("thermal") => &mut sources.thermal,
        Some("battery") => &mut sources.battery,
        Some(_) => return Err(StatsError::Parse("remote sample")),
    };
    *slot = Some(part);
    Ok(())
}
