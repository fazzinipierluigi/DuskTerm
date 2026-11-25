//! Paste preparation. Pasted text is untrusted and must not escape bracketed paste.

const BRACKET_MARKERS: [&str; 4] = ["\x1b[200~", "\x1b[201~", "\u{9b}200~", "\u{9b}201~"];

/// Bytes to send, and whether the user must confirm first.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedPaste {
    pub bytes: Vec<u8>,
    pub needs_confirmation: bool,
}

fn strip_markers(text: &str) -> String {
    let mut clean = text.to_owned();
    loop {
        let before = clean.len();
        for marker in BRACKET_MARKERS {
            clean = clean.replace(marker, "");
        }
        if clean.len() == before {
            return clean;
        }
    }
}

/// Tabby's paste options: trim surrounding whitespace and newlines, then turn line breaks
/// into spaces.
#[must_use]
pub fn transform_paste(text: &str, replace_line_breaks: bool, trim: bool) -> String {
    let text = if trim { text.trim() } else { text };
    if replace_line_breaks {
        text.replace("\r\n", " ").replace(['\r', '\n'], " ")
    } else {
        text.to_owned()
    }
}

/// Sanitizes pasted text and normalizes line endings to carriage returns.
#[must_use]
pub fn prepare_paste(text: &str, bracketed: bool) -> PreparedPaste {
    let clean: String = strip_markers(text)
        .chars()
        .filter(|ch| !ch.is_control() || matches!(ch, '\t' | '\n' | '\r'))
        .collect();
    let normalized = clean.replace("\r\n", "\r").replace('\n', "\r");
    let body = normalized.strip_suffix('\r').unwrap_or(&normalized);
    let needs_confirmation = body.contains('\r') || (!bracketed && normalized.contains('\r'));
    let mut bytes = Vec::with_capacity(normalized.len() + 12);
    if bracketed {
        bytes.extend_from_slice(b"\x1b[200~");
    }
    bytes.extend_from_slice(normalized.as_bytes());
    if bracketed {
        bytes.extend_from_slice(b"\x1b[201~");
    }
    PreparedPaste {
        bytes,
        needs_confirmation,
    }
}
