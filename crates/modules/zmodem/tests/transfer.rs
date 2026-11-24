//! ZMODEM binary framing and complete transfers between the sender and the receiver.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_zmodem::{
    Event, FrameEnd, FrameType, Header, OutgoingFile, Parsed, Parser, Receiver, Sender,
    encode_binary_header, encode_subpacket,
};

fn all_bytes() -> Vec<u8> {
    (0..=255u8).cycle().take(5000).collect()
}

#[test]
fn binary_headers_round_trip_with_both_crcs() {
    let header = Header {
        frame: FrameType::ZData,
        data: [0x18, 0x11, 0x93, 0x0d],
    };
    for crc32 in [false, true] {
        let mut parser = Parser::default();
        parser.push(&encode_binary_header(&header, crc32));
        assert_eq!(parser.next_item(), Some(Parsed::Header(header, crc32)));
        assert_eq!(parser.next_item(), None);
    }
}

#[test]
fn subpackets_round_trip_every_byte_value_split_into_single_bytes() {
    for crc32 in [false, true] {
        let mut parser = Parser::default();
        let header = Header {
            frame: FrameType::ZData,
            data: [0; 4],
        };
        let mut stream = encode_binary_header(&header, crc32);
        stream.extend_from_slice(&encode_subpacket(&all_bytes(), FrameEnd::CrcG, crc32));
        stream.extend_from_slice(&encode_subpacket(b"tail", FrameEnd::CrcE, crc32));
        let mut items = Vec::new();
        for (index, byte) in stream.iter().enumerate() {
            parser.push(std::slice::from_ref(byte));
            while let Some(item) = parser.next_item() {
                if matches!(item, Parsed::Header(..)) {
                    parser.expect_data(true);
                }
                items.push((index, item));
            }
        }
        let items: Vec<Parsed> = items.into_iter().map(|(_, item)| item).collect();
        assert_eq!(
            items,
            vec![
                Parsed::Header(header, crc32),
                Parsed::Data(all_bytes(), FrameEnd::CrcG),
                Parsed::Data(b"tail".to_vec(), FrameEnd::CrcE),
            ]
        );
    }
}

#[test]
fn corrupted_subpacket_is_reported() {
    let mut packet = encode_subpacket(b"hello world", FrameEnd::CrcW, true);
    packet[3] ^= 0x01;
    let mut parser = Parser::default();
    parser.expect_data(true);
    parser.push(&packet);
    assert_eq!(parser.next_item(), Some(Parsed::BadCrc));
}

#[test]
fn five_cancels_abort() {
    let mut parser = Parser::default();
    parser.push(b"noise\x18\x18\x18\x18\x18");
    assert_eq!(parser.next_item(), Some(Parsed::Cancelled));
}

/// Received files, then sender and receiver events.
type Outcome = (Vec<(String, Vec<u8>)>, Vec<Event>, Vec<Event>);

/// Runs both sides until neither has output. `corrupt_at` flips one bit of sender output once.
struct Link {
    sender: Sender,
    receiver: Receiver,
    files: Vec<Vec<u8>>,
    received: Vec<(String, Vec<u8>)>,
    skip: Vec<String>,
    resume: Vec<(String, usize)>,
    corrupt_at: Option<usize>,
    sent_bytes: usize,
    chunk: usize,
    reader: Option<(usize, usize)>,
    offers: usize,
}

impl Link {
    fn new(files: Vec<(&str, Vec<u8>)>) -> Self {
        let outgoing = files
            .iter()
            .map(|(name, data)| OutgoingFile {
                name: (*name).to_owned(),
                size: data.len() as u64,
                modified: 1_700_000_000,
            })
            .collect();
        let mut sender = Sender::new(outgoing);
        let mut receiver = Receiver::new();
        // The remote rz announces itself first; here the receiver plays that part.
        sender.feed(&receiver.take_output());
        Self {
            sender,
            receiver,
            files: files.into_iter().map(|(_, data)| data).collect(),
            received: Vec::new(),
            skip: Vec::new(),
            resume: Vec::new(),
            corrupt_at: None,
            sent_bytes: 0,
            chunk: usize::MAX,
            reader: None,
            offers: 0,
        }
    }

    fn deliver(&mut self, mut bytes: Vec<u8>) {
        if let Some(at) = self.corrupt_at
            && at >= self.sent_bytes
            && at < self.sent_bytes + bytes.len()
        {
            bytes[at - self.sent_bytes] ^= 0x04;
            self.corrupt_at = None;
        }
        self.sent_bytes += bytes.len();
        for piece in bytes.chunks(self.chunk.max(1)) {
            self.receiver.feed(piece);
        }
    }

    fn run(mut self) -> Outcome {
        let mut sender_events = Vec::new();
        let mut receiver_events = Vec::new();
        for _ in 0..100_000 {
            while let Some(event) = self.sender.next_event() {
                if let Event::Seek { index, offset } = event {
                    self.reader = Some((index, usize::try_from(offset).unwrap()));
                }
                sender_events.push(event);
            }
            if let (Some(want), Some((index, at))) = (self.sender.wants_data(), self.reader) {
                let data = &self.files[index];
                let end = (at + want).min(data.len());
                self.sender.push_data(&data[at..end], end == data.len());
                self.reader = Some((index, end));
            }
            let to_receiver = self.sender.take_output();
            let moved = !to_receiver.is_empty();
            self.deliver(to_receiver);
            while let Some(event) = self.receiver.next_event() {
                match &event {
                    Event::Offer { name, .. } => {
                        self.offers += 1;
                        if self.skip.contains(name) {
                            self.receiver.skip();
                        } else {
                            let resume = self
                                .resume
                                .iter()
                                .find(|(file, _)| file == name)
                                .map_or(0, |(_, at)| *at);
                            let start = self.files[self.offers - 1][..resume].to_vec();
                            self.received.push((name.clone(), start));
                            self.receiver.accept(resume as u64);
                        }
                    }
                    Event::Data(data) => self.received.last_mut().unwrap().1.extend(data),
                    _ => {}
                }
                receiver_events.push(event);
            }
            let to_sender = self.receiver.take_output();
            let answered = !to_sender.is_empty();
            self.sender.feed(&to_sender);
            if !moved && !answered && self.sender.wants_data().is_none() {
                break;
            }
        }
        (self.received, sender_events, receiver_events)
    }
}

#[test]
fn sends_several_files_with_binary_content() {
    let link = Link::new(vec![
        ("first.bin", all_bytes()),
        ("empty.txt", Vec::new()),
        ("third.txt", b"third\r\n".to_vec()),
    ]);
    let (received, sender_events, receiver_events) = link.run();
    assert_eq!(
        received,
        vec![
            ("first.bin".to_owned(), all_bytes()),
            ("empty.txt".to_owned(), Vec::new()),
            ("third.txt".to_owned(), b"third\r\n".to_vec()),
        ]
    );
    assert_eq!(sender_events.last(), Some(&Event::Finished));
    assert_eq!(receiver_events.last(), Some(&Event::Finished));
    assert_eq!(
        receiver_events.first(),
        Some(&Event::Offer {
            name: "first.bin".to_owned(),
            size: Some(5000)
        })
    );
}

#[test]
fn transfer_survives_single_byte_delivery() {
    let mut link = Link::new(vec![("data.bin", all_bytes())]);
    link.chunk = 1;
    let (received, _, events) = link.run();
    assert_eq!(received, vec![("data.bin".to_owned(), all_bytes())]);
    assert_eq!(events.last(), Some(&Event::Finished));
}

#[test]
fn corrupted_data_is_resent_from_the_last_good_position() {
    let mut link = Link::new(vec![("data.bin", all_bytes())]);
    // Past the ZFILE frames, inside the file data.
    link.corrupt_at = Some(3000);
    let (received, sender_events, events) = link.run();
    assert_eq!(received, vec![("data.bin".to_owned(), all_bytes())]);
    assert_eq!(events.last(), Some(&Event::Finished));
    let seeks = sender_events
        .iter()
        .filter(|event| matches!(event, Event::Seek { .. }))
        .count();
    assert!(seeks >= 2, "expected a resend, got {sender_events:?}");
}

#[test]
fn receiver_can_resume_a_partial_file() {
    let mut link = Link::new(vec![("data.bin", all_bytes())]);
    link.resume.push(("data.bin".to_owned(), 4096));
    let (received, sender_events, _) = link.run();
    assert_eq!(received, vec![("data.bin".to_owned(), all_bytes())]);
    assert!(sender_events.contains(&Event::Seek {
        index: 0,
        offset: 4096
    }));
}

#[test]
fn receiver_can_skip_a_file() {
    let mut link = Link::new(vec![("skip.me", b"no".to_vec())]);
    link.skip.push("skip.me".to_owned());
    let (received, sender_events, events) = link.run();
    assert_eq!(received, Vec::new());
    assert!(sender_events.contains(&Event::Skipped));
    assert_eq!(events.last(), Some(&Event::Finished));
}

#[test]
fn cancel_reaches_the_other_side() {
    let mut receiver = Receiver::new();
    receiver.take_output();
    receiver.cancel();
    let mut sender = Sender::new(Vec::new());
    sender.feed(&receiver.take_output());
    assert_eq!(sender.next_event(), Some(Event::Cancelled));
    assert!(sender.is_done() && receiver.is_done());
}

#[test]
fn sender_pauses_until_the_receiver_acknowledges() {
    let size = 4 * dt_mod_zmodem::MAX_UNACKED;
    let data: Vec<u8> = (0..=250u8).cycle().take(size).collect();
    let mut sender = Sender::new(vec![OutgoingFile {
        name: "big".to_owned(),
        size: size as u64,
        modified: 0,
    }]);
    let mut receiver = Receiver::new();
    sender.feed(&receiver.take_output());
    receiver.feed(&sender.take_output());
    assert!(matches!(receiver.next_event(), Some(Event::Offer { .. })));
    receiver.accept(0);
    sender.feed(&receiver.take_output());
    assert_eq!(
        sender.next_event(),
        Some(Event::Seek {
            index: 0,
            offset: 0
        })
    );
    // Without answers from the receiver, the sender stops at the window.
    let mut at = 0;
    while let Some(want) = sender.wants_data() {
        let end = (at + want).min(size);
        sender.push_data(&data[at..end], end == size);
        at = end;
    }
    assert_eq!(at, dt_mod_zmodem::MAX_UNACKED);
    // The acknowledgements the receiver sends open the window again.
    receiver.feed(&sender.take_output());
    sender.feed(&receiver.take_output());
    assert!(sender.wants_data().is_some());
}

#[test]
fn output_after_the_session_is_handed_back() {
    let mut link = Link::new(vec![("a.txt", b"a".to_vec())]);
    link.chunk = usize::MAX;
    let Link {
        mut sender,
        mut receiver,
        ..
    } = link;
    // Drive to the end by hand: offer, accept, data, end.
    receiver.feed(&sender.take_output());
    while let Some(event) = receiver.next_event() {
        if matches!(event, Event::Offer { .. }) {
            receiver.accept(0);
        }
    }
    sender.feed(&receiver.take_output());
    sender.next_event();
    sender.push_data(b"a", true);
    receiver.feed(&sender.take_output());
    sender.feed(&receiver.take_output());
    let mut tail = sender.take_output();
    tail.extend_from_slice(b"user@host:~$ ");
    receiver.feed(&tail);
    assert!(receiver.is_done());
    assert_eq!(receiver.take_leftover(), b"user@host:~$ ");
    let mut shell = receiver.take_output();
    shell.extend_from_slice(b"\r\nprompt$ ");
    sender.feed(&shell);
    assert!(sender.is_done());
    assert_eq!(sender.take_leftover(), b"\r\nprompt$ ");
}

#[test]
fn a_repeated_offer_while_deciding_is_not_offered_again() {
    let mut sender = Sender::new(vec![OutgoingFile {
        name: "a.txt".to_owned(),
        size: 1,
        modified: 0,
    }]);
    let mut receiver = Receiver::new();
    sender.feed(&receiver.take_output());
    let offer = sender.take_output();
    receiver.feed(&offer);
    assert!(matches!(receiver.next_event(), Some(Event::Offer { .. })));
    // The user is still choosing where to save; sz sends the same offer again.
    receiver.feed(&offer);
    assert_eq!(receiver.next_event(), None);
    receiver.accept(0);
    sender.feed(&receiver.take_output());
    assert_eq!(
        sender.next_event(),
        Some(Event::Seek {
            index: 0,
            offset: 0
        })
    );
}
