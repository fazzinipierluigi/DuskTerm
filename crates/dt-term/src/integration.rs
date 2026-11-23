//! Shell integration state and validation of untrusted OSC values.

use crate::selection::Point;
use std::time::{Duration, Instant};

/// One command reported through OSC 133.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CommandBlock {
    pub command: String,
    pub output: String,
    pub exit: Option<i32>,
    pub duration: Option<Duration>,
}

#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct BlockMarks {
    pub command_start: Option<Point>,
    pub output_start: Option<Point>,
    pub output_end: Option<Point>,
    pub exit: Option<i32>,
    pub started: Option<Instant>,
    pub duration: Option<Duration>,
}

/// Only these schemes may ever be opened from terminal output.
pub(crate) fn is_safe_link(uri: &str) -> bool {
    let Some((scheme, rest)) = uri.split_once(':') else {
        return false;
    };
    !rest.is_empty()
        && !uri.chars().any(char::is_control)
        && ["http", "https", "file"]
            .iter()
            .any(|allowed| scheme.eq_ignore_ascii_case(allowed))
}

fn hex(byte: u8) -> Option<u8> {
    char::from(byte).to_digit(16).map(|value| value as u8)
}

/// Extracts a decoded path from an OSC 7 `file://host/path` URI.
pub(crate) fn decode_cwd(uri: &[u8]) -> Option<String> {
    let rest = uri.strip_prefix(b"file://")?;
    let start = rest.iter().position(|&byte| byte == b'/')?;
    let path = &rest[start..];
    let mut decoded = Vec::with_capacity(path.len());
    let mut index = 0;
    while index < path.len() {
        if path[index] == b'%' {
            let high = hex(*path.get(index + 1)?)?;
            let low = hex(*path.get(index + 2)?)?;
            decoded.push((high << 4) | low);
            index += 3;
        } else {
            decoded.push(path[index]);
            index += 1;
        }
    }
    let text = String::from_utf8(decoded).ok()?;
    (!text.chars().any(char::is_control)).then_some(text)
}
