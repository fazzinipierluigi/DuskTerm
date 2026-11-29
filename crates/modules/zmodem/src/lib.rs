//! `DuskTerm` zmodem module: protocol framing, transfer state machines and file name safety.

mod module;
pub use module::{ID, MODULE};

mod codec;
mod transfer;

pub use codec::{
    FrameEnd, Parsed, Parser, at_position, cancel_sequence, encode_binary_header, encode_subpacket,
    position,
};
pub use transfer::{ACK_EVERY, CHUNK, Event, MAX_UNACKED, OutgoingFile, Receiver, Sender};

pub use dt_core::files::safe_file_name;
use thiserror::Error;

const ZPAD: u8 = b'*';
const ZDLE: u8 = 0x18;
const ZHEX: u8 = b'B';
const HEX_BODY: usize = 14;
const HEX_PREFIX: usize = 4;

/// Invalid protocol data.
#[derive(Clone, Copy, Debug, Eq, Error, PartialEq)]
pub enum ZmodemError {
    #[error("truncated escape sequence")]
    TruncatedEscape,
}

/// ZMODEM frame types.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
#[repr(u8)]
pub enum FrameType {
    ZRQInit = 0,
    ZRInit = 1,
    ZSInit = 2,
    ZAck = 3,
    ZFile = 4,
    ZSkip = 5,
    ZNak = 6,
    ZAbort = 7,
    ZFin = 8,
    ZRPos = 9,
    ZData = 10,
    ZEof = 11,
    ZFErr = 12,
    ZCrc = 13,
    ZChallenge = 14,
    ZCompl = 15,
    ZCan = 16,
    ZFreeCnt = 17,
    ZCommand = 18,
    ZStderr = 19,
}

impl FrameType {
    pub(crate) const fn from_raw(byte: u8) -> Option<Self> {
        Some(match byte {
            0 => Self::ZRQInit,
            1 => Self::ZRInit,
            2 => Self::ZSInit,
            3 => Self::ZAck,
            4 => Self::ZFile,
            5 => Self::ZSkip,
            6 => Self::ZNak,
            7 => Self::ZAbort,
            8 => Self::ZFin,
            9 => Self::ZRPos,
            10 => Self::ZData,
            11 => Self::ZEof,
            12 => Self::ZFErr,
            13 => Self::ZCrc,
            14 => Self::ZChallenge,
            15 => Self::ZCompl,
            16 => Self::ZCan,
            17 => Self::ZFreeCnt,
            18 => Self::ZCommand,
            19 => Self::ZStderr,
            _ => return None,
        })
    }
}

/// A frame header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Header {
    pub frame: FrameType,
    pub data: [u8; 4],
}

/// Result of decoding a header.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Decoded {
    /// The header and the bytes it used.
    Header(Header, usize),
    Incomplete,
    Invalid,
}

/// CRC-16/XMODEM.
#[must_use]
pub fn crc16(bytes: &[u8]) -> u16 {
    let mut crc: u16 = 0;
    for &byte in bytes {
        crc ^= u16::from(byte) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 == 0 {
                crc << 1
            } else {
                (crc << 1) ^ 0x1021
            };
        }
    }
    crc
}

/// CRC-32 (IEEE).
#[must_use]
pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = u32::MAX;
    for &byte in bytes {
        crc ^= u32::from(byte);
        for _ in 0..8 {
            crc = if crc & 1 == 0 {
                crc >> 1
            } else {
                (crc >> 1) ^ 0xEDB8_8320
            };
        }
    }
    !crc
}

fn push_hex(out: &mut Vec<u8>, byte: u8) {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    out.push(DIGITS[usize::from(byte >> 4)]);
    out.push(DIGITS[usize::from(byte & 15)]);
}

fn hex_value(digit: u8) -> Option<u8> {
    match digit {
        b'0'..=b'9' => Some(digit - b'0'),
        b'a'..=b'f' => Some(digit - b'a' + 10),
        _ => None,
    }
}

/// Encodes a hex header.
#[must_use]
pub fn encode_hex_header(header: &Header) -> Vec<u8> {
    let body = [
        header.frame as u8,
        header.data[0],
        header.data[1],
        header.data[2],
        header.data[3],
    ];
    let mut out = vec![ZPAD, ZPAD, ZDLE, ZHEX];
    for byte in body {
        push_hex(&mut out, byte);
    }
    for byte in crc16(&body).to_be_bytes() {
        push_hex(&mut out, byte);
    }
    out.extend_from_slice(b"\r\n");
    if !matches!(header.frame, FrameType::ZFin | FrameType::ZAck) {
        out.push(0x11);
    }
    out
}

/// Decodes a hex header at the start of `bytes`.
#[must_use]
pub fn decode_hex_header(bytes: &[u8]) -> Decoded {
    let prefix = [ZPAD, ZPAD, ZDLE, ZHEX];
    let known = bytes.len().min(HEX_PREFIX);
    if bytes[..known] != prefix[..known] {
        return Decoded::Invalid;
    }
    if bytes.len() < HEX_PREFIX + HEX_BODY {
        return Decoded::Incomplete;
    }
    let mut decoded = [0; 7];
    let (pairs, _) = bytes[HEX_PREFIX..HEX_PREFIX + HEX_BODY].as_chunks::<2>();
    for (slot, pair) in decoded.iter_mut().zip(pairs) {
        let (Some(high), Some(low)) = (hex_value(pair[0]), hex_value(pair[1])) else {
            return Decoded::Invalid;
        };
        *slot = (high << 4) | low;
    }
    if crc16(&decoded[..5]).to_be_bytes() != decoded[5..7] {
        return Decoded::Invalid;
    }
    let Some(frame) = FrameType::from_raw(decoded[0]) else {
        return Decoded::Invalid;
    };
    let mut used = HEX_PREFIX + HEX_BODY;
    for expected in [b'\r', b'\n', 0x11] {
        if bytes
            .get(used)
            .is_some_and(|byte| byte & 0x7f == expected & 0x7f)
        {
            used += 1;
        }
    }
    Decoded::Header(
        Header {
            frame,
            data: [decoded[1], decoded[2], decoded[3], decoded[4]],
        },
        used,
    )
}

const fn needs_escape(byte: u8) -> bool {
    matches!(byte, 0x18 | 0x10 | 0x11 | 0x13 | 0x90 | 0x91 | 0x93)
}

/// Escapes bytes that flow control or the protocol would interpret.
#[must_use]
pub fn zdle_escape(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(bytes.len() + bytes.len() / 8);
    for &byte in bytes {
        if needs_escape(byte) {
            out.extend_from_slice(&[ZDLE, byte ^ 0x40]);
        } else {
            out.push(byte);
        }
    }
    out
}

/// Reverses [`zdle_escape`].
///
/// # Errors
/// Returns an error if the data ends inside an escape.
pub fn zdle_unescape(bytes: &[u8]) -> Result<Vec<u8>, ZmodemError> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut input = bytes.iter();
    while let Some(&byte) = input.next() {
        if byte == ZDLE {
            let next = input.next().ok_or(ZmodemError::TruncatedEscape)?;
            out.push(next ^ 0x40);
        } else {
            out.push(byte);
        }
    }
    Ok(out)
}

/// Finds the start of a transfer in terminal output.
#[must_use]
pub fn detect_start(bytes: &[u8]) -> Option<usize> {
    bytes
        .windows(4)
        .position(|window| window == [ZPAD, ZPAD, ZDLE, ZHEX])
}
