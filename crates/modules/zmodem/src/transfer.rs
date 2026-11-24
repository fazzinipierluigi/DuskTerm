//! ZMODEM transfers without I/O: feed received bytes in, take bytes to send out, and react to
//! events. The caller owns files, timeouts and the terminal. Written from the protocol
//! description.

use crate::codec::{
    FrameEnd, Parsed, Parser, at_position, cancel_sequence, encode_binary_header, encode_subpacket,
    position,
};
use crate::{FrameType, Header, encode_hex_header};
use std::collections::VecDeque;

/// Receiver capabilities: full duplex, overlapped I/O, CRC-32.
const RECEIVER_FLAGS: u8 = 0x01 | 0x02 | 0x20;
const CAN_CRC32: u8 = 0x20;
/// Data bytes per subpacket the sender emits.
pub const CHUNK: usize = 1024;
/// The sender asks for an acknowledgement after this many bytes.
pub const ACK_EVERY: usize = 256 * 1024;
/// Bytes the sender keeps in flight without acknowledgement, so a slow link never queues a
/// whole file in memory.
pub const MAX_UNACKED: usize = 1024 * 1024;

/// Something the caller must act on.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Event {
    /// The remote offers a file. Answer with [`Receiver::accept`] or [`Receiver::skip`].
    Offer { name: String, size: Option<u64> },
    /// Received file data, in order, for the accepted file.
    Data(Vec<u8>),
    /// The current file is complete.
    FileDone,
    /// The remote skipped the current outgoing file.
    Skipped,
    /// Send file `index` from byte `offset`, through [`Sender::push_data`].
    Seek { index: usize, offset: u64 },
    /// The session ended normally.
    Finished,
    /// The remote or the caller aborted the session.
    Cancelled,
}

fn header(frame: FrameType, data: [u8; 4]) -> Header {
    Header { frame, data }
}

/// File metadata in a `ZFILE` subpacket: name, then size, mtime and mode.
fn parse_file_info(data: &[u8]) -> (String, Option<u64>) {
    let mut parts = data.splitn(2, |&byte| byte == 0);
    let name = String::from_utf8_lossy(parts.next().unwrap_or_default()).into_owned();
    let size = parts
        .next()
        .and_then(|rest| rest.split(|&byte| byte == b' ' || byte == 0).next())
        .and_then(|field| std::str::from_utf8(field).ok())
        .and_then(|field| field.parse().ok());
    (name, size)
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum ReceiveState {
    Idle,
    SessionInit,
    FileInfo,
    Deciding,
    Accepted,
    Data,
    Done,
}

/// Receives files the remote sends with `sz`.
#[derive(Debug)]
pub struct Receiver {
    parser: Parser,
    state: ReceiveState,
    offset: u64,
    discarding: bool,
    /// The data of a repeated `ZFILE` is dropped while the user decides on the first.
    repeat_offer: bool,
    out: Vec<u8>,
    events: VecDeque<Event>,
}

impl Default for Receiver {
    fn default() -> Self {
        Self::new()
    }
}

impl Receiver {
    /// A receiver that already answered the sender's `ZRQINIT`.
    #[must_use]
    pub fn new() -> Self {
        let mut receiver = Self {
            parser: Parser::default(),
            state: ReceiveState::Idle,
            offset: 0,
            discarding: false,
            repeat_offer: false,
            out: Vec::new(),
            events: VecDeque::new(),
        };
        receiver.send_init();
        receiver
    }

    fn send_init(&mut self) {
        let init = header(FrameType::ZRInit, [0, 0, 0, RECEIVER_FLAGS]);
        self.out.extend_from_slice(&encode_hex_header(&init));
    }

    fn send_position(&mut self, frame: FrameType) {
        self.out
            .extend_from_slice(&encode_hex_header(&at_position(frame, self.offset)));
    }

    /// Bytes received from the remote.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.push(bytes);
        if self.state == ReceiveState::Done {
            return;
        }
        while let Some(item) = self.parser.next_item() {
            self.handle(item);
            if self.state == ReceiveState::Done {
                break;
            }
        }
    }

    fn handle(&mut self, item: Parsed) {
        match item {
            Parsed::Cancelled => self.finish(Event::Cancelled),
            Parsed::BadCrc => {
                if matches!(self.state, ReceiveState::Data | ReceiveState::Accepted) {
                    self.discarding = false;
                    self.state = ReceiveState::Accepted;
                    self.send_position(FrameType::ZRPos);
                }
            }
            Parsed::Header(header, _) => self.on_header(header),
            Parsed::Data(data, end) => self.on_data(data, end),
        }
    }

    fn on_header(&mut self, header: Header) {
        match header.frame {
            FrameType::ZRQInit if self.state == ReceiveState::Idle => self.send_init(),
            FrameType::ZSInit => {
                self.parser.expect_data(true);
                self.state = ReceiveState::SessionInit;
            }
            FrameType::ZFile => {
                self.parser.expect_data(true);
                if self.state == ReceiveState::Deciding {
                    self.repeat_offer = true;
                } else {
                    self.state = ReceiveState::FileInfo;
                }
            }
            FrameType::ZData => {
                if !matches!(self.state, ReceiveState::Accepted | ReceiveState::Data) {
                    return;
                }
                self.parser.expect_data(true);
                if position(&header) == self.offset {
                    self.discarding = false;
                    self.state = ReceiveState::Data;
                } else {
                    self.discarding = true;
                    self.send_position(FrameType::ZRPos);
                }
            }
            FrameType::ZEof if position(&header) == self.offset => {
                if matches!(self.state, ReceiveState::Accepted | ReceiveState::Data) {
                    self.events.push_back(Event::FileDone);
                    self.state = ReceiveState::Idle;
                    self.send_init();
                }
            }
            FrameType::ZFin => {
                self.out
                    .extend_from_slice(&encode_hex_header(&header_zero(FrameType::ZFin)));
                self.finish(Event::Finished);
            }
            FrameType::ZAbort | FrameType::ZFErr | FrameType::ZCan => {
                self.finish(Event::Cancelled);
            }
            _ => {}
        }
    }

    fn on_data(&mut self, data: Vec<u8>, end: FrameEnd) {
        if std::mem::take(&mut self.repeat_offer) {
            return;
        }
        match self.state {
            ReceiveState::SessionInit => {
                self.out
                    .extend_from_slice(&encode_hex_header(&header_zero(FrameType::ZAck)));
                self.state = ReceiveState::Idle;
            }
            ReceiveState::FileInfo => {
                let (name, size) = parse_file_info(&data);
                self.state = ReceiveState::Deciding;
                self.events.push_back(Event::Offer { name, size });
            }
            ReceiveState::Data if !self.discarding => {
                self.offset += data.len() as u64;
                if !data.is_empty() {
                    self.events.push_back(Event::Data(data));
                }
                if matches!(end, FrameEnd::CrcQ | FrameEnd::CrcW) {
                    self.send_position(FrameType::ZAck);
                }
            }
            _ => {}
        }
    }

    fn finish(&mut self, event: Event) {
        self.state = ReceiveState::Done;
        self.parser.expect_data(false);
        self.events.push_back(event);
    }

    /// Accepts the offered file, resuming at `offset` bytes already saved.
    pub fn accept(&mut self, offset: u64) {
        if self.state == ReceiveState::Deciding {
            self.offset = offset;
            self.state = ReceiveState::Accepted;
            self.send_position(FrameType::ZRPos);
        }
    }

    /// Declines the offered file.
    pub fn skip(&mut self) {
        if self.state == ReceiveState::Deciding {
            self.state = ReceiveState::Idle;
            self.out
                .extend_from_slice(&encode_hex_header(&header_zero(FrameType::ZSkip)));
        }
    }

    /// Aborts the session.
    pub fn cancel(&mut self) {
        if self.state != ReceiveState::Done {
            self.out.extend_from_slice(&cancel_sequence());
            self.finish(Event::Cancelled);
        }
    }

    /// Bytes to send to the remote.
    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Bytes of the current file received so far.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Terminal output that followed the end of the session, without the sender's `OO`.
    pub fn take_leftover(&mut self) -> Vec<u8> {
        let rest = self.parser.take_rest();
        let start = rest.iter().take_while(|&&byte| byte == b'O').count().min(2);
        rest[start..].to_vec()
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.state == ReceiveState::Done
    }
}

const fn header_zero(frame: FrameType) -> Header {
    Header {
        frame,
        data: [0; 4],
    }
}

/// A file to send.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct OutgoingFile {
    pub name: String,
    pub size: u64,
    /// Modification time, seconds since the Unix epoch.
    pub modified: u64,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum SendState {
    /// Waiting for the receiver's `ZRINIT`.
    Waiting,
    /// `ZFILE` sent; waiting for `ZRPOS` or `ZSKIP`.
    Offered,
    /// Streaming data.
    Sending,
    /// `ZEOF` sent; waiting for `ZRINIT`.
    EofSent,
    /// `ZFIN` sent; waiting for the receiver's `ZFIN`.
    Finishing,
    Done,
}

/// Sends files to a remote `rz`.
#[derive(Debug)]
pub struct Sender {
    parser: Parser,
    files: Vec<OutgoingFile>,
    index: usize,
    state: SendState,
    crc32: bool,
    offset: u64,
    /// Highest position the receiver acknowledged.
    acked: u64,
    /// Position of the last acknowledgement request.
    asked: u64,
    out: Vec<u8>,
    events: VecDeque<Event>,
}

impl Sender {
    #[must_use]
    pub fn new(files: Vec<OutgoingFile>) -> Self {
        Self {
            parser: Parser::default(),
            files,
            index: 0,
            state: SendState::Waiting,
            crc32: false,
            offset: 0,
            acked: 0,
            asked: 0,
            out: Vec::new(),
            events: VecDeque::new(),
        }
    }

    /// Bytes received from the remote.
    pub fn feed(&mut self, bytes: &[u8]) {
        self.parser.push(bytes);
        if self.state == SendState::Done {
            return;
        }
        while let Some(item) = self.parser.next_item() {
            match item {
                Parsed::Cancelled => self.finish(Event::Cancelled),
                Parsed::Header(header, _) => self.on_header(header),
                Parsed::Data(..) | Parsed::BadCrc => {}
            }
            if self.state == SendState::Done {
                break;
            }
        }
    }

    fn on_header(&mut self, header: Header) {
        match header.frame {
            FrameType::ZRInit => match self.state {
                SendState::Waiting => {
                    self.crc32 = header.data[3] & CAN_CRC32 != 0;
                    self.offer_next();
                }
                SendState::EofSent => {
                    self.events.push_back(Event::FileDone);
                    self.index += 1;
                    self.offer_next();
                }
                _ => {}
            },
            FrameType::ZRPos if matches!(self.state, SendState::Offered | SendState::Sending) => {
                let size = self.files.get(self.index).map_or(0, |file| file.size);
                self.offset = position(&header).min(size);
                self.acked = self.offset;
                self.asked = self.offset;
                self.state = SendState::Sending;
                let data =
                    encode_binary_header(&at_position(FrameType::ZData, self.offset), self.crc32);
                self.out.extend_from_slice(&data);
                self.events.push_back(Event::Seek {
                    index: self.index,
                    offset: self.offset,
                });
            }
            FrameType::ZSkip if matches!(self.state, SendState::Offered | SendState::Sending) => {
                self.events.push_back(Event::Skipped);
                self.index += 1;
                self.offer_next();
            }
            FrameType::ZAck if self.state == SendState::Sending => {
                self.acked = self.acked.max(position(&header));
            }
            FrameType::ZFin if self.state == SendState::Finishing => {
                self.out.extend_from_slice(b"OO");
                self.finish(Event::Finished);
            }
            FrameType::ZAbort | FrameType::ZFErr | FrameType::ZCan => {
                self.finish(Event::Cancelled);
            }
            _ => {}
        }
    }

    fn offer_next(&mut self) {
        let Some(file) = self.files.get(self.index) else {
            self.state = SendState::Finishing;
            self.out
                .extend_from_slice(&encode_hex_header(&header_zero(FrameType::ZFin)));
            return;
        };
        let mut info = file.name.as_bytes().to_vec();
        info.push(0);
        info.extend_from_slice(format!("{} {:o} 100644 0", file.size, file.modified).as_bytes());
        info.push(0);
        self.out.extend_from_slice(&encode_binary_header(
            &header_zero(FrameType::ZFile),
            self.crc32,
        ));
        self.out
            .extend_from_slice(&encode_subpacket(&info, FrameEnd::CrcW, self.crc32));
        self.offset = 0;
        self.state = SendState::Offered;
    }

    /// How many bytes the sender wants next, while it streams a file.
    #[must_use]
    pub fn wants_data(&self) -> Option<usize> {
        if self.state != SendState::Sending {
            return None;
        }
        let in_flight =
            usize::try_from(self.offset.saturating_sub(self.acked)).unwrap_or(usize::MAX);
        let room = MAX_UNACKED.saturating_sub(in_flight);
        (room > 0).then(|| room.min(CHUNK))
    }

    /// File data after the last [`Event::Seek`]. `last` ends the file.
    pub fn push_data(&mut self, chunk: &[u8], last: bool) {
        if self.state != SendState::Sending {
            return;
        }
        let after = self.offset + chunk.len() as u64;
        let end = if last {
            FrameEnd::CrcE
        } else if after - self.asked >= ACK_EVERY as u64 {
            self.asked = after;
            FrameEnd::CrcQ
        } else {
            FrameEnd::CrcG
        };
        self.out
            .extend_from_slice(&encode_subpacket(chunk, end, self.crc32));
        self.offset += chunk.len() as u64;
        if last {
            let eof = encode_binary_header(&at_position(FrameType::ZEof, self.offset), self.crc32);
            self.out.extend_from_slice(&eof);
            self.state = SendState::EofSent;
        }
    }

    fn finish(&mut self, event: Event) {
        self.state = SendState::Done;
        self.events.push_back(event);
    }

    /// Aborts the session.
    pub fn cancel(&mut self) {
        if self.state != SendState::Done {
            self.out.extend_from_slice(&cancel_sequence());
            self.finish(Event::Cancelled);
        }
    }

    pub fn take_output(&mut self) -> Vec<u8> {
        std::mem::take(&mut self.out)
    }

    pub fn next_event(&mut self) -> Option<Event> {
        self.events.pop_front()
    }

    /// Bytes of the current file sent so far.
    #[must_use]
    pub const fn offset(&self) -> u64 {
        self.offset
    }

    /// Terminal output that followed the end of the session.
    pub fn take_leftover(&mut self) -> Vec<u8> {
        self.parser.take_rest()
    }

    /// Index of the file being offered or sent.
    #[must_use]
    pub const fn current(&self) -> usize {
        self.index
    }

    #[must_use]
    pub fn is_done(&self) -> bool {
        self.state == SendState::Done
    }
}
