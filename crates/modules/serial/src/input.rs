//! What the keyboard sends to the port, as Tabby's `TerminalStreamProcessor`: as typed, with a
//! local echo, or one line at a time from a small line editor, as text or as hex bytes.

use crate::SerialError;

const CLEAR_LINE: &[u8] = b"\x1b[2K";
const RED: &[u8] = b"\x1b[31m";
const RESET: &[u8] = b"\x1b[0m";

/// How typed keys reach the port, as Tabby's `inputMode`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum InputMode {
    /// Sent as typed.
    #[default]
    Normal,
    /// Sent as typed and shown at once.
    LocalEcho,
    /// Edited locally and sent on Enter.
    Readline,
    /// As `Readline`, with the line read as hex bytes.
    ReadlineHex,
}

impl InputMode {
    const fn line_based(self) -> bool {
        matches!(self, Self::Readline | Self::ReadlineHex)
    }
}

/// Newline conversion, as Tabby's `inputNewlines` and `outputNewlines`.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum NewlineConversion {
    /// Tabby's Keep.
    #[default]
    None,
    Strip,
    /// Every CR, LF or CRLF becomes CR.
    Cr,
    Lf,
    CrLf,
    /// A CR before every LF.
    ImplicitCr,
    /// An LF after every CR.
    ImplicitLf,
}

/// Applies a newline conversion, as Tabby's `replaceNewlines`.
#[must_use]
pub fn replace_newlines(data: &[u8], mode: NewlineConversion) -> Vec<u8> {
    let replacement: &[u8] = match mode {
        NewlineConversion::None => return data.to_vec(),
        NewlineConversion::ImplicitCr => return expand(data, b'\n', b"\r\n"),
        NewlineConversion::ImplicitLf => return expand(data, b'\r', b"\r\n"),
        NewlineConversion::Strip => b"",
        NewlineConversion::Cr => b"\r",
        NewlineConversion::Lf => b"\n",
        NewlineConversion::CrLf => b"\r\n",
    };
    let mut out = Vec::with_capacity(data.len());
    let mut bytes = data.iter().copied().peekable();
    while let Some(byte) = bytes.next() {
        match byte {
            b'\r' => {
                bytes.next_if_eq(&b'\n');
                out.extend_from_slice(replacement);
            }
            b'\n' => out.extend_from_slice(replacement),
            _ => out.push(byte),
        }
    }
    out
}

fn expand(data: &[u8], from: u8, to: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 8);
    for &byte in data {
        if byte == from {
            out.extend_from_slice(to);
        } else {
            out.push(byte);
        }
    }
    out
}

/// Reads a line of hex bytes, as Tabby's hex input: tokens split by spaces, an optional `0x`.
///
/// # Errors
/// Returns an error naming the first token that is not an even number of hex digits.
pub fn parse_hex_line(line: &str) -> Result<Vec<u8>, SerialError> {
    let mut out = Vec::new();
    for token in line.split_whitespace() {
        let digits = token
            .strip_prefix("0x")
            .or_else(|| token.strip_prefix("0X"))
            .unwrap_or(token);
        let invalid = || SerialError::InvalidHex(token.to_owned());
        // `from_str_radix` alone would accept a sign, as in `+4`.
        if digits.is_empty()
            || digits.len() % 2 != 0
            || !digits.bytes().all(|byte| byte.is_ascii_hexdigit())
        {
            return Err(invalid());
        }
        for pair in digits.as_bytes().chunks(2) {
            let text = std::str::from_utf8(pair).map_err(|_| invalid())?;
            out.push(u8::from_str_radix(text, 16).map_err(|_| invalid())?);
        }
    }
    Ok(out)
}

/// A service line as Tabby's serial tab writes it: a white ` Serial ` badge, then the message.
#[must_use]
pub fn service_line(message: &str) -> Vec<u8> {
    let mut out = b"\r\n\x1b[30;47m Serial \x1b[0m ".to_vec();
    out.extend_from_slice(message.as_bytes());
    out.extend_from_slice(b"\r\n");
    out
}

/// What one keyboard input gives.
#[derive(Debug, Default, Eq, PartialEq)]
pub struct Fed {
    /// Bytes for the port, before the input newline conversion.
    pub to_port: Vec<u8>,
    /// Bytes for the terminal: the echo and the prompt.
    pub to_screen: Vec<u8>,
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Escape {
    #[default]
    None,
    Started,
    /// Inside a CSI or SS3 sequence, until its final byte.
    Sequence,
}

/// The line editor of the readline modes, with Tabby's prompts `> ` and `hex> `. It outlives a
/// port session, so the text typed but not sent yet survives a reconnect.
#[derive(Clone, Debug)]
pub struct LineEditor {
    mode: InputMode,
    pending: Vec<u8>,
    prompt_visible: bool,
    escape: Escape,
    last_cr: bool,
    invalid_hex: String,
    port_closed: Vec<u8>,
}

impl LineEditor {
    #[must_use]
    pub fn new(mode: InputMode) -> Self {
        Self {
            mode,
            pending: Vec::new(),
            prompt_visible: false,
            escape: Escape::None,
            last_cr: false,
            invalid_hex: "Invalid hex value".to_owned(),
            port_closed: service_line("Port closed"),
        }
    }

    /// Tabby's "Port closed" service line, already translated.
    #[must_use]
    pub fn with_port_closed_text(mut self, text: &str) -> Self {
        self.port_closed = service_line(text);
        self
    }

    /// The text shown before the bad token when a hex line is refused, already translated.
    #[must_use]
    pub fn with_invalid_hex_text(mut self, text: &str) -> Self {
        text.clone_into(&mut self.invalid_hex);
        self
    }

    #[must_use]
    pub const fn mode(&self) -> InputMode {
        self.mode
    }

    /// The typed text not sent yet.
    #[must_use]
    pub fn pending(&self) -> &[u8] {
        &self.pending
    }

    /// Whether the prompt is on screen, so output must clear it first.
    #[must_use]
    pub const fn prompt_visible(&self) -> bool {
        self.prompt_visible
    }

    fn prompt(&self) -> &'static [u8] {
        if self.mode == InputMode::ReadlineHex {
            b"hex> "
        } else {
            b"> "
        }
    }

    /// Handles keyboard bytes.
    pub fn feed_terminal(&mut self, bytes: &[u8]) -> Fed {
        self.feed(bytes, true)
    }

    /// Handles keyboard bytes while the port is closed: the line is edited as usual, but Enter
    /// keeps it pending and shows "Port closed", so it is sent once the port opens again.
    /// The other modes have nothing to hold the bytes in: they show "Port closed" and send
    /// nothing, so no key is dropped without a word.
    pub fn feed_offline(&mut self, bytes: &[u8]) -> Fed {
        if !self.mode.line_based() {
            return Fed {
                to_port: Vec::new(),
                to_screen: self.port_closed.clone(),
            };
        }
        let mut fed = self.feed(bytes, false);
        fed.to_port.clear();
        fed
    }

    fn feed(&mut self, bytes: &[u8], port_open: bool) -> Fed {
        let mut fed = Fed::default();
        match self.mode {
            InputMode::Normal => fed.to_port = bytes.to_vec(),
            InputMode::LocalEcho => {
                fed.to_screen = replace_newlines(bytes, NewlineConversion::CrLf);
                fed.to_port = bytes.to_vec();
            }
            InputMode::Readline | InputMode::ReadlineHex => {
                if !self.prompt_visible {
                    fed.to_screen = self.after_output();
                }
                for &byte in bytes {
                    self.edit(byte, port_open, &mut fed);
                }
            }
        }
        fed
    }

    fn redraw(&self, out: &mut Vec<u8>) {
        out.push(b'\r');
        out.extend_from_slice(CLEAR_LINE);
        out.extend_from_slice(self.prompt());
        out.extend_from_slice(&self.pending);
    }

    fn edit(&mut self, byte: u8, port_open: bool, fed: &mut Fed) {
        let after_cr = std::mem::replace(&mut self.last_cr, byte == b'\r');
        match self.escape {
            Escape::Started if matches!(byte, b'[' | b'O') => {
                self.escape = Escape::Sequence;
                return;
            }
            // A lone ESC: the byte after it is a key of its own.
            Escape::Started => self.escape = Escape::None,
            Escape::Sequence => {
                if (0x40..=0x7e).contains(&byte) {
                    self.escape = Escape::None;
                }
                return;
            }
            Escape::None => {}
        }
        match byte {
            0x1b => self.escape = Escape::Started,
            b'\n' if after_cr => {}
            b'\r' | b'\n' if port_open => self.enter(fed),
            b'\r' | b'\n' => {
                fed.to_screen.extend_from_slice(&self.port_closed);
                self.redraw(&mut fed.to_screen);
            }
            0x7f | 0x08 => {
                while self.pending.pop().is_some_and(|b| b & 0xc0 == 0x80) {}
                self.redraw(&mut fed.to_screen);
            }
            0x15 => {
                self.pending.clear();
                self.redraw(&mut fed.to_screen);
            }
            byte if byte >= 0x20 => {
                self.pending.push(byte);
                fed.to_screen.push(byte);
            }
            _ => {}
        }
    }

    fn enter(&mut self, fed: &mut Fed) {
        fed.to_screen.extend_from_slice(b"\r\n");
        if self.mode == InputMode::ReadlineHex {
            match parse_hex_line(&String::from_utf8_lossy(&self.pending)) {
                Ok(bytes) => {
                    self.pending.clear();
                    fed.to_port.extend_from_slice(&bytes);
                }
                // The line stays pending, so the user can fix it.
                Err(error) => {
                    let token = match error {
                        SerialError::InvalidHex(token) => token,
                        other => other.to_string(),
                    };
                    fed.to_screen.extend_from_slice(RED);
                    fed.to_screen.extend_from_slice(self.invalid_hex.as_bytes());
                    fed.to_screen.extend_from_slice(b": ");
                    fed.to_screen.extend_from_slice(token.as_bytes());
                    fed.to_screen.extend_from_slice(RESET);
                    fed.to_screen.extend_from_slice(b"\r\n");
                }
            }
        } else {
            fed.to_port.append(&mut self.pending);
            fed.to_port.push(b'\n');
        }
        fed.to_screen.extend_from_slice(self.prompt());
        fed.to_screen.extend_from_slice(&self.pending);
    }

    /// Clears the prompt line before port output is shown. Empty when no prompt is shown.
    pub fn before_output(&mut self) -> Vec<u8> {
        if !self.prompt_visible {
            return Vec::new();
        }
        self.prompt_visible = false;
        let mut out = b"\r".to_vec();
        out.extend_from_slice(CLEAR_LINE);
        out
    }

    /// Shows the prompt and the pending text below the output, once it has settled.
    pub fn after_output(&mut self) -> Vec<u8> {
        if !self.mode.line_based() || self.prompt_visible {
            return Vec::new();
        }
        self.prompt_visible = true;
        let mut out = b"\r\n".to_vec();
        out.extend_from_slice(self.prompt());
        out.extend_from_slice(&self.pending);
        out
    }

    /// Forgets that the prompt is on screen, as after the terminal was cleared or reconnected.
    pub const fn hide_prompt(&mut self) {
        self.prompt_visible = false;
    }
}
