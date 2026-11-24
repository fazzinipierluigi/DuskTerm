//! ZMODEM framing and file name safety.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_zmodem::{
    Decoded, FrameType, Header, crc16, crc32, decode_hex_header, detect_start, encode_hex_header,
    safe_file_name, zdle_escape, zdle_unescape,
};

#[test]
fn crc_known_values() {
    assert_eq!(crc16(b"123456789"), 0x31C3);
    assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
}

#[test]
fn hex_header_round_trip() {
    let header = Header {
        frame: FrameType::ZRInit,
        data: [1, 2, 3, 0x23],
    };
    let bytes = encode_hex_header(&header);
    assert!(bytes.starts_with(b"**\x18B01"));
    assert_eq!(
        decode_hex_header(&bytes),
        Decoded::Header(header, bytes.len())
    );
}

#[test]
fn corrupted_header_is_rejected() {
    let mut bytes = encode_hex_header(&Header {
        frame: FrameType::ZFile,
        data: [0; 4],
    });
    bytes[6] = if bytes[6] == b'1' { b'2' } else { b'1' };
    assert_eq!(decode_hex_header(&bytes), Decoded::Invalid);
}

#[test]
fn partial_header_needs_more() {
    let bytes = encode_hex_header(&Header {
        frame: FrameType::ZFin,
        data: [0; 4],
    });
    assert_eq!(decode_hex_header(&bytes[..8]), Decoded::Incomplete);
}

#[test]
fn zdle_round_trip_covers_all_bytes() {
    let all: Vec<u8> = (0..=255).collect();
    let escaped = zdle_escape(&all);
    // 0x18 is the escape introducer, so only the flow-control bytes must be absent.
    for control in [0x10, 0x11, 0x13, 0x90, 0x91, 0x93] {
        assert!(!escaped.contains(&control), "{control:#x} sent raw");
    }
    assert_eq!(zdle_unescape(&escaped).unwrap(), all);
    assert!(zdle_unescape(&[0x18]).is_err());
}

#[test]
fn detects_transfer_start() {
    assert!(detect_start(b"output rz\r**\x18B00000000000000\r\n").is_some());
    assert!(detect_start(b"plain ** text").is_none());
}

#[test]
fn file_names_cannot_escape_the_target_folder() {
    assert_eq!(safe_file_name("report.txt").unwrap(), "report.txt");
    assert_eq!(safe_file_name("dir/report.txt").unwrap(), "report.txt");
    assert_eq!(
        safe_file_name("C:\\temp\\report.txt").unwrap(),
        "report.txt"
    );
    for bad in [
        "",
        ".",
        "..",
        "../",
        "a/..",
        "/",
        "bad\0name",
        "new\nline",
        "\u{1b}[31m",
    ] {
        assert!(safe_file_name(bad).is_none(), "{bad:?}");
    }
}
