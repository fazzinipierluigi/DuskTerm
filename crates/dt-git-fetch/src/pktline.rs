//! pkt-line framing: a 4-digit hex length (counting itself), then the payload. `0000` is a
//! flush, `0001` a delimiter and `0002` a response end.

use crate::GitError;

/// The largest pkt-line git sends or accepts, header included.
const MAX_PKT: usize = 65520;

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Pkt<'a> {
    Flush,
    Delim,
    End,
    Data(&'a [u8]),
}

/// Reads pkt-lines from an answer held in memory.
pub(crate) struct Reader<'a> {
    data: &'a [u8],
}

impl<'a> Reader<'a> {
    pub(crate) fn new(data: &'a [u8]) -> Self {
        Self { data }
    }

    /// The next pkt-line, or `None` when the data ends exactly at a pkt-line boundary.
    pub(crate) fn next_pkt(&mut self) -> Result<Option<Pkt<'a>>, GitError> {
        if self.data.is_empty() {
            return Ok(None);
        }
        let (head, rest) = self.data.split_at_checked(4).ok_or_else(truncated)?;
        let length = parse_length(head)?;
        let pkt = match length {
            0 => Pkt::Flush,
            1 => Pkt::Delim,
            2 => Pkt::End,
            3 => return Err(GitError::Protocol("invalid pkt-line length 3".into())),
            _ if length > MAX_PKT => {
                return Err(GitError::Protocol(format!(
                    "pkt-line of {length} bytes is too long"
                )));
            }
            _ => {
                let (payload, rest) = rest.split_at_checked(length - 4).ok_or_else(truncated)?;
                self.data = rest;
                return Ok(Some(Pkt::Data(payload)));
            }
        };
        self.data = rest;
        Ok(Some(pkt))
    }

    /// The next pkt-line; the end of the data is an error.
    pub(crate) fn expect_pkt(&mut self) -> Result<Pkt<'a>, GitError> {
        self.next_pkt()?.ok_or_else(truncated)
    }
}

pub(crate) fn truncated() -> GitError {
    GitError::Corrupt("the answer ended early".into())
}

fn parse_length(head: &[u8]) -> Result<usize, GitError> {
    head.iter().try_fold(0usize, |length, byte| {
        let digit = char::from(*byte)
            .to_digit(16)
            .ok_or_else(|| GitError::Protocol("invalid pkt-line length".into()))?;
        // At most four hex digits, so this never overflows.
        Ok(length * 16 + digit as usize)
    })
}

/// A data line without its trailing newline.
pub(crate) fn text(payload: &[u8]) -> &[u8] {
    payload.strip_suffix(b"\n").unwrap_or(payload)
}

/// Appends one data pkt-line holding `line` and a newline.
pub(crate) fn push_line(out: &mut Vec<u8>, line: &str) {
    // Request lines are short and built by this crate.
    let length = line.len() + 5;
    out.extend_from_slice(format!("{length:04x}").as_bytes());
    out.extend_from_slice(line.as_bytes());
    out.push(b'\n');
}

pub(crate) fn push_flush(out: &mut Vec<u8>) {
    out.extend_from_slice(b"0000");
}

pub(crate) fn push_delim(out: &mut Vec<u8>) {
    out.extend_from_slice(b"0001");
}

#[cfg(test)]
#[allow(clippy::unwrap_used, clippy::cast_possible_truncation)]
mod tests {
    use super::*;

    fn all(data: &[u8]) -> Result<Vec<Pkt<'_>>, GitError> {
        let mut reader = Reader::new(data);
        let mut out = Vec::new();
        while let Some(pkt) = reader.next_pkt()? {
            out.push(pkt);
        }
        Ok(out)
    }

    #[test]
    fn reads_lines_and_specials() {
        let mut data = Vec::new();
        push_line(&mut data, "version 2");
        push_delim(&mut data);
        push_flush(&mut data);
        data.extend_from_slice(b"0002");
        assert_eq!(
            all(&data).unwrap(),
            vec![Pkt::Data(b"version 2\n"), Pkt::Delim, Pkt::Flush, Pkt::End]
        );
    }

    #[test]
    fn malformed_lengths_are_errors() {
        for data in [
            &b"0003"[..],
            b"00",
            b"zzzz",
            b"0009abc",
            b"fff0abcd",
            b"000",
        ] {
            assert!(all(data).is_err(), "{data:?}");
        }
        // Every prefix of a valid stream ends cleanly or with an error, never a panic.
        let mut data = Vec::new();
        push_line(&mut data, "abc def");
        push_flush(&mut data);
        for cut in 0..data.len() {
            let _ = all(&data[..cut]);
        }
    }
}
