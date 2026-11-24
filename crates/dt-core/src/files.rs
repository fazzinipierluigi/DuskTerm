//! File name safety for names received from remote systems.

const RESERVED: [&str; 22] = [
    "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
    "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
];

const fn is_bidi_control(character: char) -> bool {
    matches!(character, '\u{200E}' | '\u{200F}' | '\u{202A}'..='\u{202E}' | '\u{2066}'..='\u{2069}')
}

/// Reduces a remote name to a base name that is safe on every platform, or rejects it.
///
/// Colons, Windows device names and trailing dots or spaces are refused everywhere, because a
/// file saved on one system may later be copied to another.
#[must_use]
pub fn safe_file_name(name: &str) -> Option<&str> {
    if name.ends_with(['/', '\\']) {
        return None;
    }
    let base = name.rsplit(['/', '\\']).next()?;
    if base.is_empty() || base.ends_with(['.', ' ']) || base.contains(':') {
        return None;
    }
    if base
        .chars()
        .any(|character| character.is_control() || is_bidi_control(character))
    {
        return None;
    }
    let stem = base.split('.').next().unwrap_or(base);
    let reserved = RESERVED
        .iter()
        .any(|device| stem.eq_ignore_ascii_case(device));
    (!reserved).then_some(base)
}
