//! ZMODEM framing beyond hex headers: binary headers with CRC-16 or CRC-32, data subpackets,
//! and an incremental parser over a byte stream. Written from the protocol description.

use crate::{FrameType, Header, crc16, crc32};

pub(crate) const ZPAD: u8 = b'*';
pub(crate) const ZDLE: u8 = 0x18;
const ZBIN: u8 = b'A';
const ZHEX: u8 = b'B';
const ZBIN32: u8 = b'C';
const ZRUB0: u8 = b'l';
const ZRUB1: u8 = b'm';

/// Longest data subpacket accepted, so a broken stream cannot grow memory without bound.
pub(crate) const MAX_SUBPACKET: usize = 64 * 1024;

/// How a data subpacket ends, which tells the receiver what comes next.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FrameEnd {
    /// End of frame; a header follows.
    CrcE = b'h' as isize,
    /// More data follows, no reply expected.
    CrcG = b'i' as isize,
    /// More data follows, a `ZACK` is expected.
    CrcQ = b'j' as isize,
    /// End of frame, a `ZACK` is expected.
    CrcW = b'k' as isize,
}

impl FrameEnd {
    const fn from_byte(byte: u8) -> Option<Self> {
        Some(match byte {
            b'h' => Self::CrcE,
            b'i' => Self::CrcG,
            b'j' => Self::CrcQ,
            b'k' => Self::CrcW,
            _ => return None,
        })
    }
}

/// What the parser found.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Parsed {
    /// A header, and whether its frame used CRC-32.
    Header(Header, bool),
    /// A data subpacket with a valid CRC.
    Data(Vec<u8>, FrameEnd),
    /// A frame or subpacket failed its CRC check.
    BadCrc,
    /// Five cancel characters: the peer aborted.
    Cancelled,
}

const fn escaped(byte: u8) -> bool {
    matches!(
        byte,
        0x18 | 0x10 | 0x11 | 0x13 | 0x90 | 0x91 | 0x93 | 0x0d | 0x8d
    )
}

/// Appends `bytes` with ZDLE escapes.
pub(crate) fn escape_into(out: &mut Vec<u8>, bytes: &[u8]) {
    let mut start = 0;
    for (index, &byte) in bytes.iter().enumerate() {
        if escaped(byte) {
            out.extend_from_slice(&bytes[start..index]);
            out.extend_from_slice(&[ZDLE, byte ^ 0x40]);
            start = index + 1;
        }
    }
    out.extend_from_slice(&bytes[start..]);
}

/// A binary header, with CRC-32 when the peer supports it.
#[must_use]
pub fn encode_binary_header(header: &Header, crc32_mode: bool) -> Vec<u8> {
    let body = [
        header.frame as u8,
        header.data[0],
        header.data[1],
        header.data[2],
        header.data[3],
    ];
    let mut out = vec![ZPAD, ZDLE, if crc32_mode { ZBIN32 } else { ZBIN }];
    escape_into(&mut out, &body);
    if crc32_mode {
        escape_into(&mut out, &crc32(&body).to_le_bytes());
    } else {
        escape_into(&mut out, &crc16(&body).to_be_bytes());
    }
    out
}

/// A data subpacket.
#[must_use]
pub fn encode_subpacket(data: &[u8], end: FrameEnd, crc32_mode: bool) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + data.len() / 16 + 8);
    escape_into(&mut out, data);
    out.extend_from_slice(&[ZDLE, end as u8]);
    if crc32_mode {
        let mut crc = data.to_vec();
        crc.push(end as u8);
        escape_into(&mut out, &crc32(&crc).to_le_bytes());
    } else {
        let mut crc = data.to_vec();
        crc.push(end as u8);
        escape_into(&mut out, &crc16(&crc).to_be_bytes());
    }
    out
}

/// Decodes one escaped byte at `bytes[at..]`. `None` when more input is needed.
fn unescape_one(bytes: &[u8], at: usize) -> Option<(u8, usize)> {
    let byte = *bytes.get(at)?;
    if byte != ZDLE {
        return Some((byte, 1));
    }
    let next = *bytes.get(at + 1)?;
    let value = match next {
        ZRUB0 => 0x7f,
        ZRUB1 => 0xff,
        other => other ^ 0x40,
    };
    Some((value, 2))
}

/// Reads `count` escaped bytes. `None` when more input is needed.
fn read_escaped(bytes: &[u8], mut at: usize, count: usize) -> Option<(Vec<u8>, usize)> {
    let start = at;
    let mut out = Vec::with_capacity(count);
    while out.len() < count {
        let (value, used) = unescape_one(bytes, at)?;
        out.push(value);
        at += used;
    }
    Some((out, at - start))
}

/// An incremental parser. Input arrives in chunks of any size.
#[derive(Debug, Default)]
pub struct Parser {
    buffer: Vec<u8>,
    /// Start of the unparsed bytes. Parsed bytes are dropped on the next push, so parsing a
    /// large input stays linear.
    start: usize,
    /// Five cancel characters arrived.
    cancelled: bool,
    /// A data subpacket is expected after the last header.
    expect_data: bool,
    crc32_mode: bool,
}

impl Parser {
    /// Data subpackets follow the last header, as after `ZFILE`, `ZDATA` and `ZSINIT`.
    pub const fn expect_data(&mut self, expect: bool) {
        self.expect_data = expect;
    }

    pub fn push(&mut self, bytes: &[u8]) {
        if self.start > 0 {
            self.buffer.drain(..self.start);
            self.start = 0;
        }
        // Only the new bytes, with the four before them, can complete a cancel sequence.
        let context = self.buffer.len().saturating_sub(4);
        self.buffer.extend_from_slice(bytes);
        if self.buffer[context..]
            .windows(5)
            .any(|window| window == [ZDLE; 5])
        {
            self.cancelled = true;
        }
    }

    /// Bytes received but not parsed.
    #[must_use]
    pub fn pending(&self) -> usize {
        self.buffer.len() - self.start
    }

    /// Takes every unparsed byte.
    pub fn take_rest(&mut self) -> Vec<u8> {
        let rest = self.rest().to_vec();
        self.start = self.buffer.len();
        rest
    }

    fn rest(&self) -> &[u8] {
        &self.buffer[self.start..]
    }

    fn consume(&mut self, count: usize) {
        self.start = (self.start + count).min(self.buffer.len());
    }

    /// The next complete item, if any.
    pub fn next_item(&mut self) -> Option<Parsed> {
        if self.cancelled {
            self.cancelled = false;
            self.start = self.buffer.len();
            return Some(Parsed::Cancelled);
        }
        if self.expect_data {
            return self.next_subpacket();
        }
        self.next_header()
    }

    fn next_header(&mut self) -> Option<Parsed> {
        loop {
            // Skip noise before the header.
            let Some(skip) = self.rest().iter().position(|&byte| byte == ZPAD) else {
                self.start = self.buffer.len();
                return None;
            };
            self.consume(skip);
            let pads = self.rest().iter().take_while(|&&byte| byte == ZPAD).count();
            match self.rest().get(pads) {
                None => return None,
                Some(&ZDLE) => break,
                Some(_) => self.consume(pads),
            }
        }
        let rest = self.rest();
        let at = rest.iter().take_while(|&&byte| byte == ZPAD).count();
        let kind = *rest.get(at + 1)?;
        let body_at = at + 2;
        let parsed = match kind {
            ZHEX => {
                // Body, CRC and line ending: no more than 17 bytes.
                let end = rest.len().min(body_at + 17);
                let mut prefixed = vec![ZPAD, ZPAD, ZDLE, ZHEX];
                prefixed.extend_from_slice(&rest[body_at..end]);
                match crate::decode_hex_header(&prefixed) {
                    crate::Decoded::Incomplete => return None,
                    crate::Decoded::Invalid => {
                        self.consume(body_at);
                        return Some(Parsed::BadCrc);
                    }
                    crate::Decoded::Header(header, used) => {
                        self.consume(body_at + used - 4);
                        (header, false)
                    }
                }
            }
            ZBIN | ZBIN32 => {
                let crc32_mode = kind == ZBIN32;
                let length = 5 + if crc32_mode { 4 } else { 2 };
                let (raw, used) = read_escaped(rest, body_at, length)?;
                self.consume(body_at + used);
                let valid = if crc32_mode {
                    crc32(&raw[..5]).to_le_bytes() == raw[5..9]
                } else {
                    crc16(&raw[..5]).to_be_bytes() == raw[5..7]
                };
                match (valid, FrameType::from_raw(raw[0])) {
                    (true, Some(frame)) => (
                        Header {
                            frame,
                            data: [raw[1], raw[2], raw[3], raw[4]],
                        },
                        crc32_mode,
                    ),
                    _ => return Some(Parsed::BadCrc),
                }
            }
            _ => {
                self.consume(body_at);
                return Some(Parsed::BadCrc);
            }
        };
        self.crc32_mode = parsed.1;
        Some(Parsed::Header(parsed.0, parsed.1))
    }

    fn next_subpacket(&mut self) -> Option<Parsed> {
        let crc_length = if self.crc32_mode { 4 } else { 2 };
        let rest = self.rest();
        let mut data = Vec::new();
        let mut at = 0;
        loop {
            // Copy plain runs at once; only escapes need care.
            let Some(run) = rest[at..].iter().position(|&byte| byte == ZDLE) else {
                if rest.len() > MAX_SUBPACKET * 2 + 16 {
                    self.start = self.buffer.len();
                    self.expect_data = false;
                    return Some(Parsed::BadCrc);
                }
                return None;
            };
            data.extend_from_slice(&rest[at..at + run]);
            at += run;
            let next = *rest.get(at + 1)?;
            if let Some(end) = FrameEnd::from_byte(next) {
                let (crc, used) = read_escaped(rest, at + 2, crc_length)?;
                self.consume(at + 2 + used);
                data.push(end as u8);
                let valid = if self.crc32_mode {
                    crc32(&data).to_le_bytes()[..] == crc[..]
                } else {
                    crc16(&data).to_be_bytes()[..] == crc[..]
                };
                data.pop();
                if !valid || matches!(end, FrameEnd::CrcE | FrameEnd::CrcW) {
                    self.expect_data = false;
                }
                if !valid {
                    return Some(Parsed::BadCrc);
                }
                return Some(Parsed::Data(data, end));
            }
            let (value, used) = unescape_one(rest, at)?;
            data.push(value);
            at += used;
            if data.len() > MAX_SUBPACKET {
                self.consume(at);
                self.expect_data = false;
                return Some(Parsed::BadCrc);
            }
        }
    }
}

/// Header data as a little-endian file position.
#[must_use]
pub const fn position(header: &Header) -> u64 {
    u32::from_le_bytes(header.data) as u64
}

/// A header carrying a file position.
#[must_use]
pub fn at_position(frame: FrameType, offset: u64) -> Header {
    Header {
        frame,
        data: u32::try_from(offset).unwrap_or(u32::MAX).to_le_bytes(),
    }
}

/// The abort sequence: eight cancels, then eight backspaces to clean the line.
#[must_use]
pub fn cancel_sequence() -> Vec<u8> {
    let mut out = vec![ZDLE; 8];
    out.extend_from_slice(&[0x08; 8]);
    out
}
