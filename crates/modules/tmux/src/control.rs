//! tmux control mode (`tmux -C` / `tmux -CC`, the "CONTROL MODE" section of the tmux manual):
//! an incremental parser for what tmux writes and an encoder for the commands `DuskTerm` sends.
//!
//! tmux writes one notification per line. A command's reply sits between `%begin` and `%end`
//! (or `%error`) lines carrying the same command number; notifications never come inside a
//! reply. Pane output arrives as `%output %<pane> <data>` (or `%extended-output` once
//! `pause-after` is set) with every byte below a space and the backslash written as a
//! three-digit octal escape. `tmux -CC` wraps the whole stream in a DCS (`ESC P 1000 p` …
//! `ESC \`), which the parser drops.
//!
//! The parser takes bytes in any chunking, never panics, and bounds what it holds: a line longer
//! than [`MAX_LINE`] is dropped, a reply keeps at most [`MAX_REPLY_LINES`] lines.

use std::fmt::Write as _;

/// The longest line kept, in bytes. tmux sends pane output in reads of a few KiB, each byte at
/// most four once escaped, so real lines are far shorter.
pub const MAX_LINE: usize = 4 << 20;
/// The most reply lines a block keeps; later ones are dropped.
pub const MAX_REPLY_LINES: usize = 10_000;
/// The most bytes of reply lines a block keeps.
const MAX_REPLY_BYTES: usize = 16 << 20;
/// Input bytes per `send-keys` line, so a line stays well under what tmux reads at once.
const KEYS_PER_LINE: usize = 1000;

/// One line of the control stream, or one whole reply.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Notification {
    /// A command's reply starts. Its lines come with the [`Notification::End`] or
    /// [`Notification::Error`] that has the same `number`. `flags` bit 0: the command came from
    /// this client (the attach itself is not).
    Begin {
        time: u64,
        number: u64,
        flags: u32,
    },
    /// A command succeeded, with its reply lines.
    End {
        time: u64,
        number: u64,
        flags: u32,
        lines: Vec<String>,
    },
    /// A command failed, with its error lines.
    Error {
        time: u64,
        number: u64,
        flags: u32,
        lines: Vec<String>,
    },
    /// Output of a pane, unescaped.
    Output {
        pane: u32,
        data: Vec<u8>,
    },
    /// Output of a pane with `pause-after` set: how long tmux held it.
    ExtendedOutput {
        pane: u32,
        age_ms: u64,
        data: Vec<u8>,
    },
    WindowAdd(u32),
    WindowClose(u32),
    WindowRenamed {
        window: u32,
        name: String,
    },
    /// A window's panes changed: its layout string, read with [`crate::layout::parse_layout`].
    LayoutChange {
        window: u32,
        layout: String,
    },
    /// The client is now attached to this session.
    SessionChanged {
        session: u32,
        name: String,
    },
    SessionRenamed(String),
    /// A session was created or destroyed.
    SessionsChanged,
    /// A session's current window changed.
    SessionWindowChanged {
        session: u32,
        window: u32,
    },
    /// A window's active pane changed.
    WindowPaneChanged {
        window: u32,
        pane: u32,
    },
    PaneModeChanged(u32),
    /// tmux stopped sending a pane's output (`pause-after`); `refresh-client -A %N:continue`
    /// resumes it.
    Pause(u32),
    Continue(u32),
    /// The client is leaving control mode, with tmux's reason.
    Exit(Option<String>),
    /// A line this parser does not read, kept for logging.
    Unknown(String),
}

struct Block {
    number: u64,
    lines: Vec<String>,
    bytes: usize,
}

/// Reads a control-mode stream. Feed it bytes as they arrive.
#[derive(Default)]
pub struct ControlParser {
    line: Vec<u8>,
    /// The current line went past [`MAX_LINE`]: it is dropped up to its end.
    overflow: bool,
    block: Option<Block>,
}

impl ControlParser {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Bytes held for an unfinished line.
    #[must_use]
    pub fn buffered(&self) -> usize {
        self.line.len()
    }

    /// Whether a reply block is open.
    #[must_use]
    pub const fn in_block(&self) -> bool {
        self.block.is_some()
    }

    /// Reads `bytes`, returning the notifications of every line they finish.
    pub fn feed(&mut self, bytes: &[u8]) -> Vec<Notification> {
        let mut out = Vec::new();
        let mut rest = bytes;
        while !rest.is_empty() {
            let (part, finished) = match rest.iter().position(|b| *b == b'\n') {
                Some(end) => (&rest[..end], true),
                None => (rest, false),
            };
            rest = &rest[part.len() + usize::from(finished)..];
            // A whole line within the chunk is read in place: no copy under heavy output.
            if finished && !self.overflow && self.line.is_empty() && part.len() <= MAX_LINE {
                self.read_line(part, &mut out);
                continue;
            }
            if !self.overflow {
                if self.line.len() + part.len() > MAX_LINE {
                    self.overflow = true;
                    self.line = Vec::new();
                } else {
                    self.line.extend_from_slice(part);
                }
            }
            if finished {
                if self.overflow {
                    self.overflow = false;
                } else {
                    let mut line = std::mem::take(&mut self.line);
                    self.read_line(&line, &mut out);
                    // The buffer is kept for the next split line.
                    line.clear();
                    self.line = line;
                }
            }
        }
        out
    }

    fn read_line(&mut self, raw: &[u8], out: &mut Vec<Notification>) {
        let line = strip_dcs(raw.strip_suffix(b"\r").unwrap_or(raw));
        if let Some(block) = &mut self.block {
            if let Some((kind, time, number, flags)) = guard_line(line)
                && kind != Guard::Begin
                && number == block.number
            {
                let lines = std::mem::take(&mut block.lines);
                self.block = None;
                out.push(if kind == Guard::End {
                    Notification::End {
                        time,
                        number,
                        flags,
                        lines,
                    }
                } else {
                    Notification::Error {
                        time,
                        number,
                        flags,
                        lines,
                    }
                });
            } else if block.lines.len() < MAX_REPLY_LINES
                && block.bytes + line.len() <= MAX_REPLY_BYTES
            {
                block.bytes += line.len();
                block.lines.push(String::from_utf8_lossy(line).into_owned());
            }
            return;
        }
        if line.is_empty() {
            return;
        }
        if let Some((Guard::Begin, time, number, flags)) = guard_line(line) {
            self.block = Some(Block {
                number,
                lines: Vec::new(),
                bytes: 0,
            });
            out.push(Notification::Begin {
                time,
                number,
                flags,
            });
            return;
        }
        out.push(notification(line));
    }
}

/// Drops the DCS start `tmux -CC` puts before its first line and the string terminator after
/// its last.
fn strip_dcs(line: &[u8]) -> &[u8] {
    let mut line = line;
    if let Some(rest) = line.strip_prefix(b"\x1bP")
        && let Some(end) = rest.iter().position(|b| *b == b'p')
        && rest[..end].iter().all(u8::is_ascii_digit)
    {
        line = &rest[end + 1..];
    }
    line.strip_prefix(b"\x1b\\").unwrap_or(line)
}

#[derive(Clone, Copy, Eq, PartialEq)]
enum Guard {
    Begin,
    End,
    Error,
}

/// `%begin`, `%end` or `%error` with their three numbers.
fn guard_line(line: &[u8]) -> Option<(Guard, u64, u64, u32)> {
    let text = std::str::from_utf8(line).ok()?;
    let mut words = text.split(' ');
    let kind = match words.next()? {
        "%begin" => Guard::Begin,
        "%end" => Guard::End,
        "%error" => Guard::Error,
        _ => return None,
    };
    let time = words.next()?.parse().ok()?;
    let number = words.next()?.parse().ok()?;
    let flags = words.next()?.parse().ok()?;
    words
        .next()
        .is_none()
        .then_some((kind, time, number, flags))
}

/// An id written with its sigil: `%3` for a pane, `@2` for a window, `$0` for a session.
fn id(word: &str, sigil: char) -> Option<u32> {
    word.strip_prefix(sigil)?.parse().ok()
}

fn notification(line: &[u8]) -> Notification {
    let unknown = || Notification::Unknown(String::from_utf8_lossy(line).into_owned());
    // Output data is bytes; everything else is text.
    let (keyword, rest) = match line.iter().position(|b| *b == b' ') {
        Some(space) => (&line[..space], &line[space + 1..]),
        None => (line, &b""[..]),
    };
    match keyword {
        b"%output" => {
            let Some(space) = rest.iter().position(|b| *b == b' ') else {
                return unknown();
            };
            let Some(pane) = std::str::from_utf8(&rest[..space])
                .ok()
                .and_then(|word| id(word, '%'))
            else {
                return unknown();
            };
            return Notification::Output {
                pane,
                data: unescape(&rest[space + 1..]),
            };
        }
        b"%extended-output" => {
            // `%extended-output %<pane> <age> … : <data>`: fields before ` : ` may grow.
            let Some(colon) = rest.windows(3).position(|w| w == b" : ") else {
                return unknown();
            };
            let head = String::from_utf8_lossy(&rest[..colon]);
            let mut words = head.split(' ');
            let pane = words.next().and_then(|word| id(word, '%'));
            let age = words.next().and_then(|word| word.parse().ok());
            let (Some(pane), Some(age_ms)) = (pane, age) else {
                return unknown();
            };
            return Notification::ExtendedOutput {
                pane,
                age_ms,
                data: unescape(&rest[colon + 3..]),
            };
        }
        _ => {}
    }
    let Ok(keyword) = std::str::from_utf8(keyword) else {
        return unknown();
    };
    let rest = String::from_utf8_lossy(rest);
    let (first, tail) = rest.split_once(' ').unwrap_or((&rest, ""));
    let parsed = match keyword {
        "%window-add" => id(first, '@').map(Notification::WindowAdd),
        "%window-close" => id(first, '@').map(Notification::WindowClose),
        "%window-renamed" => id(first, '@').map(|window| Notification::WindowRenamed {
            window,
            name: tail.to_owned(),
        }),
        "%layout-change" => id(first, '@').and_then(|window| {
            let layout = tail.split(' ').next().filter(|layout| !layout.is_empty())?;
            Some(Notification::LayoutChange {
                window,
                layout: layout.to_owned(),
            })
        }),
        "%session-changed" => id(first, '$').map(|session| Notification::SessionChanged {
            session,
            name: tail.to_owned(),
        }),
        // Older tmux sends only the name; newer sends the session id first.
        "%session-renamed" => Some(Notification::SessionRenamed(
            if id(first, '$').is_some() && !tail.is_empty() {
                tail.to_owned()
            } else {
                rest.clone().into_owned()
            },
        )),
        "%sessions-changed" => Some(Notification::SessionsChanged),
        "%session-window-changed" => id(first, '$').and_then(|session| {
            let window = id(tail.split(' ').next()?, '@')?;
            Some(Notification::SessionWindowChanged { session, window })
        }),
        "%window-pane-changed" => id(first, '@').and_then(|window| {
            let pane = id(tail.split(' ').next()?, '%')?;
            Some(Notification::WindowPaneChanged { window, pane })
        }),
        "%pane-mode-changed" => id(first, '%').map(Notification::PaneModeChanged),
        "%pause" => id(first, '%').map(Notification::Pause),
        "%continue" => id(first, '%').map(Notification::Continue),
        "%exit" => Some(Notification::Exit(
            (!rest.is_empty()).then(|| rest.clone().into_owned()),
        )),
        _ => None,
    };
    parsed.unwrap_or_else(unknown)
}

/// Decodes tmux's `\ooo` octal escapes. A backslash not followed by three octal digits stays.
#[must_use]
pub fn unescape(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len());
    let mut i = 0;
    while i < data.len() {
        if data[i] == b'\\'
            && let Some(digits) = data.get(i + 1..i + 4)
            && digits.iter().all(|d| (b'0'..=b'7').contains(d))
        {
            let value = digits
                .iter()
                .fold(0u32, |acc, d| acc * 8 + u32::from(d - b'0'));
            // `\777` is not a byte; it never comes from tmux and is kept as it is.
            if let Ok(byte) = u8::try_from(value) {
                out.push(byte);
                i += 4;
                continue;
            }
        }
        out.push(data[i]);
        i += 1;
    }
    out
}

/// A command `DuskTerm` sends to tmux.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ControlCommand {
    /// Input typed into a pane, as hex so any byte goes through.
    SendKeys {
        pane: u32,
        bytes: Vec<u8>,
    },
    /// The client's size, which tmux lays every window out in.
    Resize {
        cols: u16,
        rows: u16,
    },
    SelectPane(u32),
    SelectWindow(u32),
    NewWindow,
    /// `vertical`: a vertical divider, panes side by side (`split-window -h`).
    SplitPane {
        pane: u32,
        vertical: bool,
    },
    KillPane(u32),
    /// `pane` moved beside `target` (`move-pane`): side by side when `vertical` (tmux's `-h`,
    /// as [`Self::SplitPane`]), else stacked; before it (left or above) when `before`.
    MovePane {
        pane: u32,
        target: u32,
        vertical: bool,
        before: bool,
    },
    /// `pane` and `target` trade places.
    SwapPane {
        pane: u32,
        target: u32,
    },
    /// `pane` leaves its window for a new window of its own (`break-pane`), which tmux shows.
    BreakPane(u32),
    /// `pane` joins the window of `target`, on its right (`join-pane -h`).
    JoinPane {
        pane: u32,
        target: u32,
    },
    KillWindow(u32),
    RenameWindow {
        window: u32,
        name: String,
    },
    /// One pane's size inside its window.
    ResizePane {
        pane: u32,
        cols: u16,
        rows: u16,
    },
    Detach,
    /// Every window of the session, read with [`parse_window_line`].
    ListWindows,
    /// A pane's visible screen with its colors.
    CapturePane(u32),
    /// A pane's cursor, read with [`parse_cursor`].
    PaneCursor(u32),
    /// Pause a pane's output once tmux has held it for this many seconds, instead of letting
    /// a flooding pane fall ever further behind.
    PauseAfter(u32),
    /// Resume a paused pane.
    Continue(u32),
}

/// The `list-windows` format [`parse_window_line`] reads: the name last, so spaces stay in it.
const WINDOW_FORMAT: &str =
    "#{window_id} #{window_active} #{pane_id} #{window_layout} #{window_name}";

/// The command line of `cmd`, newline included. [`ControlCommand::SendKeys`] may give several
/// lines; each line is one command, and tmux answers each with its own reply block.
#[must_use]
pub fn command(cmd: ControlCommand) -> Vec<u8> {
    let line = match cmd {
        ControlCommand::SendKeys { pane, bytes } => {
            let mut out = String::new();
            for chunk in bytes.chunks(KEYS_PER_LINE) {
                let _ = write!(out, "send-keys -t %{pane} -H");
                for byte in chunk {
                    let _ = write!(out, " {byte:02x}");
                }
                out.push('\n');
            }
            return out.into_bytes();
        }
        ControlCommand::Resize { cols, rows } => format!("refresh-client -C {cols}x{rows}"),
        ControlCommand::SelectPane(pane) => format!("select-pane -t %{pane}"),
        ControlCommand::SelectWindow(window) => format!("select-window -t @{window}"),
        ControlCommand::NewWindow => "new-window".to_owned(),
        ControlCommand::SplitPane { pane, vertical } => {
            format!(
                "split-window {} -t %{pane}",
                if vertical { "-h" } else { "-v" }
            )
        }
        ControlCommand::KillPane(pane) => format!("kill-pane -t %{pane}"),
        ControlCommand::MovePane {
            pane,
            target,
            vertical,
            before,
        } => format!(
            "move-pane {}{} -s %{pane} -t %{target}",
            if vertical { "-h" } else { "-v" },
            if before { " -b" } else { "" }
        ),
        ControlCommand::SwapPane { pane, target } => {
            format!("swap-pane -s %{pane} -t %{target}")
        }
        ControlCommand::BreakPane(pane) => format!("break-pane -s %{pane}"),
        ControlCommand::JoinPane { pane, target } => {
            format!("join-pane -h -s %{pane} -t %{target}")
        }
        ControlCommand::KillWindow(window) => format!("kill-window -t @{window}"),
        ControlCommand::RenameWindow { window, name } => {
            format!("rename-window -t @{window} {}", quote(&name))
        }
        ControlCommand::ResizePane { pane, cols, rows } => {
            format!("resize-pane -t %{pane} -x {cols} -y {rows}")
        }
        ControlCommand::Detach => "detach-client".to_owned(),
        ControlCommand::ListWindows => format!("list-windows -F {}", quote(WINDOW_FORMAT)),
        ControlCommand::CapturePane(pane) => format!("capture-pane -p -e -J -t %{pane}"),
        ControlCommand::PaneCursor(pane) => {
            format!(
                "display-message -p -t %{pane} {}",
                quote("#{cursor_x} #{cursor_y}")
            )
        }
        ControlCommand::PauseAfter(seconds) => format!("refresh-client -f pause-after={seconds}"),
        ControlCommand::Continue(pane) => {
            format!("refresh-client -A {}", quote(&format!("%{pane}:continue")))
        }
    };
    let mut out = line.into_bytes();
    out.push(b'\n');
    out
}

/// One literal tmux argument: single-quoted, a quote written as `'\''`. Control characters
/// (a newline would end the command line) become spaces.
fn quote(text: &str) -> String {
    let clean: String = text
        .chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .collect();
    dt_module_api::shell::quote_always(&clean)
}

/// A window, from a [`ControlCommand::ListWindows`] reply line.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct WindowInfo {
    pub window: u32,
    /// The session's current window.
    pub active: bool,
    /// The window's active pane.
    pub pane: u32,
    pub layout: String,
    pub name: String,
}

/// Reads a [`ControlCommand::ListWindows`] reply line.
#[must_use]
pub fn parse_window_line(line: &str) -> Option<WindowInfo> {
    let mut words = line.splitn(5, ' ');
    let window = id(words.next()?, '@')?;
    let active = match words.next()? {
        "1" => true,
        "0" => false,
        _ => return None,
    };
    let pane = id(words.next()?, '%')?;
    let layout = words.next()?.to_owned();
    let name = words.next().unwrap_or_default().to_owned();
    Some(WindowInfo {
        window,
        active,
        pane,
        layout,
        name,
    })
}

/// Reads a [`ControlCommand::PaneCursor`] reply: column and row, from 0.
#[must_use]
pub fn parse_cursor(lines: &[String]) -> Option<(u16, u16)> {
    let (x, y) = lines.first()?.split_once(' ')?;
    Some((x.trim().parse().ok()?, y.trim().parse().ok()?))
}

/// What to write into a fresh terminal so it shows a [`ControlCommand::CapturePane`] reply with
/// the cursor at `cursor`: the screen is cleared, each line drawn from its start. Blank rows at
/// the bottom are left out: tmux's pane may be taller than this one, and writing them would
/// scroll the top rows out. The spaces `-J` keeps at a line's end are dropped, so a line never
/// wraps on them in a narrower pane; spaces before a color change stay.
#[must_use]
pub fn repaint(lines: &[String], cursor: Option<(u16, u16)>) -> Vec<u8> {
    let mut out = b"\x1b[0m\x1b[H\x1b[2J".to_vec();
    let lines: Vec<&str> = lines
        .iter()
        .map(|line| line.trim_end_matches(' '))
        .collect();
    let shown = lines
        .iter()
        .rposition(|line| !line.is_empty())
        .map_or(0, |last| last + 1);
    for (row, line) in lines[..shown].iter().enumerate() {
        out.extend_from_slice(b"\x1b[0m");
        out.extend_from_slice(line.as_bytes());
        if row + 1 < shown {
            out.extend_from_slice(b"\r\n");
        }
    }
    out.extend_from_slice(b"\x1b[0m");
    if let Some((x, y)) = cursor {
        out.extend_from_slice(
            format!("\x1b[{};{}H", u32::from(y) + 1, u32::from(x) + 1).as_bytes(),
        );
    }
    out
}
