#![allow(clippy::expect_used)]
//! Every notice shown to the user goes through the catalog: a string literal handed straight
//! to a notice call, or built into an `Err(..)` or `map_err(..)` that reaches the user, must sit
//! inside `tr(` or `tr_with(`.
//!
//! It reads one call at a time. It cannot see a message assembled across statements (a `let`
//! that is shown later), text from a library error, or a literal that a helper translates
//! afterwards (the ZMODEM status line does that). Those are checked by hand.

use std::path::{Path, PathBuf};

// `extra_notice(` and `sync_notice(` end in `notice(`, so they are matched too.
const CALLS: [&str; 8] = [
    "notice(",
    "service_line(",
    "MessageBox::new(",
    "show_line(",
    "output(",
    "end_connection(",
    "Err(",
    "map_err(",
];

fn sources(dir: &Path, out: &mut Vec<PathBuf>) {
    for entry in std::fs::read_dir(dir).expect("read dir").flatten() {
        let path = entry.path();
        if path.is_dir() {
            sources(&path, out);
        } else if path.extension().is_some_and(|e| e == "rs") {
            out.push(path);
        }
    }
}

/// End of the string literal that starts at `start` (the index of its opening quote).
fn literal_end(text: &[u8], start: usize) -> usize {
    let mut i = start + 1;
    while i < text.len() && text[i] != b'"' {
        i += if text[i] == b'\\' { 2 } else { 1 };
    }
    i
}

/// A literal counts when it has a lowercase letter outside `{placeholders}`; `SSH: ` alone is a
/// name, not a sentence.
fn is_prose(literal: &str) -> bool {
    let mut depth = 0;
    let mut chars = literal.chars();
    while let Some(c) = chars.next() {
        if c == '\\' {
            // An escape: `\r`, `\n`, `\x1b` are not words.
            if chars.next() == Some('x') {
                chars.nth(1);
            }
            continue;
        }
        match c {
            '{' => depth += 1,
            '}' => depth -= 1,
            c if depth == 0 && c.is_lowercase() => return true,
            _ => {}
        }
    }
    false
}

/// Text that is not shown to the user: errors handed back to the AI model as tool results, the
/// MCP socket, the import command's own output and the benchmark kit's `bench-pty` command.
const ENGLISH_ON_PURPOSE: [&str; 4] = [
    "ai/serve.rs",
    "ai/mcp.rs",
    "import_keychain.rs",
    "bench_pty.rs",
];
const MODEL_FACING: [&str; 2] = ["the chat was closed", "the terminal did not answer in time"];

fn offenders(path: &Path, source: &str) -> Vec<String> {
    let bytes = source.as_bytes();
    let mut found = Vec::new();
    if ENGLISH_ON_PURPOSE.iter().any(|name| path.ends_with(name)) {
        return found;
    }
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'"' {
            i = literal_end(bytes, i) + 1;
            continue;
        }
        let Some(call) = CALLS.iter().find(|c| bytes[i..].starts_with(c.as_bytes())) else {
            i += 1;
            continue;
        };
        let glued = source[..i]
            .chars()
            .next_back()
            .is_some_and(char::is_alphanumeric);
        let definition = source[..i].trim_end().ends_with("fn");
        i += call.len();
        if definition || glued {
            continue;
        }
        // Arguments run to the matching parenthesis; what sits inside `tr(..)` or `tr_with(..)`
        // is the catalog's already.
        let (mut depth, mut j) = (1, i);
        let mut translated_from = None;
        while j < bytes.len() && depth > 0 {
            match bytes[j] {
                b'(' => {
                    depth += 1;
                    let before = source[..j].trim_end();
                    if translated_from.is_none()
                        && (before.ends_with("tr") || before.ends_with("tr_with"))
                    {
                        translated_from = Some(depth);
                    }
                }
                b')' => {
                    if translated_from == Some(depth) {
                        translated_from = None;
                    }
                    depth -= 1;
                }
                b'"' => {
                    let end = literal_end(bytes, j);
                    let text = &source[j + 1..end];
                    if translated_from.is_none() && is_prose(text) && !MODEL_FACING.contains(&text)
                    {
                        let line = source[..j].matches('\n').count() + 1;
                        found.push(format!("{}:{line}", path.display()));
                    }
                    j = end;
                }
                _ => {}
            }
            j += 1;
        }
    }
    found
}

#[test]
fn notices_go_through_the_catalog() {
    let mut files = Vec::new();
    sources(
        &Path::new(env!("CARGO_MANIFEST_DIR")).join("src"),
        &mut files,
    );
    let mut bad = Vec::new();
    for file in files {
        let text = std::fs::read_to_string(&file).expect("read source");
        // Unit tests print fixed lines of their own.
        let code = text.split("#[cfg(test)]").next().unwrap_or(&text);
        bad.extend(offenders(&file, code));
    }
    assert!(
        bad.is_empty(),
        "notices not in the catalog:\n{}",
        bad.join("\n")
    );
}

/// The delete confirmations are built from Tabby's key, so the Italian text is Tabby's.
#[test]
fn delete_confirmation_uses_tabbys_key() {
    let source = std::fs::read_to_string(
        Path::new(env!("CARGO_MANIFEST_DIR")).join("src/settings/sections/profiles.rs"),
    )
    .expect("read profiles.rs");
    assert_eq!(
        source.matches("tr_with(\"Delete \\\"{name}\\\"?\"").count(),
        2
    );
    dt_core::i18n::set_language(dt_core::i18n::Language::Italian);
    let text = dt_core::i18n::tr_with("Delete \"{name}\"?", &[("name", "lab")]);
    dt_core::i18n::set_language(dt_core::i18n::Language::English);
    assert_eq!(text, "Vuoi eliminare \"lab\"?");
}
