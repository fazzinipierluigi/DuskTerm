//! File name safety for names received from remote systems.

/// Reduces a remote name to a safe base name, or rejects it.
#[must_use]
pub fn safe_file_name(name: &str) -> Option<&str> {
    if name.ends_with(['/', '\\']) {
        return None;
    }
    let base = name.rsplit(['/', '\\']).next()?;
    let valid =
        !base.is_empty() && base != "." && base != ".." && !base.chars().any(char::is_control);
    valid.then_some(base)
}
