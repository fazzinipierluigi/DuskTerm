//! Hotkey parsing and matching.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_core::commands::{action, actions};
use dt_core::hotkeys::{Chord, HotkeyMap, HotkeyMatcher, HotkeyResult, parse_sequence};
use std::collections::BTreeMap;

fn chord(text: &str) -> Chord {
    Chord::parse(text).unwrap()
}

fn matcher(user: &[(&str, &[&str])]) -> HotkeyMatcher {
    let config: BTreeMap<String, Vec<String>> = user
        .iter()
        .map(|(id, keys)| {
            (
                (*id).to_owned(),
                keys.iter().map(|key| (*key).to_owned()).collect(),
            )
        })
        .collect();
    HotkeyMatcher::new(HotkeyMap::from_config(&config))
}

#[test]
fn parses_tabby_syntax() {
    let parsed = chord("Ctrl-Shift-T");
    assert!(parsed.ctrl && parsed.shift && !parsed.alt);
    assert_eq!(parsed.key, "t");
    assert_eq!(chord("Ctrl--").key, "-");
    assert_eq!(chord("Ctrl-Shift--").key, "-");
    assert_eq!(chord("Ctrl-=").key, "=");
    assert_eq!(chord("Ctrl-,").key, ",");
    assert_eq!(chord("Alt-PageUp").key, "pageup");
    assert!(chord("⌘-T").meta);
    assert_eq!(chord("F11").key, "f11");
    assert_eq!(parse_sequence("Ctrl-K Ctrl-C").unwrap().len(), 2);
    assert!(Chord::parse("Ctrl-").is_none());
    assert!(Chord::parse("").is_none());
}

#[test]
fn single_chord_matches() {
    let mut hotkeys = matcher(&[]);
    assert_eq!(
        hotkeys.press(chord("Ctrl-Shift-T")),
        HotkeyResult::Matched("new-tab".to_owned())
    );
    assert_eq!(
        hotkeys.press(chord("Ctrl-Shift-P")),
        HotkeyResult::Matched("command-selector".to_owned())
    );
}

#[test]
fn multi_chord_matches() {
    let mut hotkeys = matcher(&[("new-tab", &["Ctrl-K Ctrl-T"])]);
    assert_eq!(hotkeys.press(chord("Ctrl-K")), HotkeyResult::Pending);
    assert_eq!(
        hotkeys.press(chord("Ctrl-T")),
        HotkeyResult::Matched("new-tab".to_owned())
    );
}

#[test]
fn unrelated_key_after_partial_passes_through() {
    let mut hotkeys = matcher(&[("new-tab", &["Ctrl-K Ctrl-T"])]);
    assert_eq!(hotkeys.press(chord("Ctrl-K")), HotkeyResult::Pending);
    assert_eq!(
        hotkeys.press(chord("X")),
        HotkeyResult::Passthrough(vec![chord("Ctrl-K"), chord("X")])
    );
    assert_eq!(
        hotkeys.press(chord("Y")),
        HotkeyResult::Passthrough(vec![chord("Y")])
    );
}

#[test]
fn pending_chord_can_be_flushed() {
    let mut hotkeys = matcher(&[("new-tab", &["Ctrl-K Ctrl-T"])]);
    assert_eq!(hotkeys.press(chord("Ctrl-K")), HotkeyResult::Pending);
    assert_eq!(hotkeys.flush(), vec![chord("Ctrl-K")]);
    assert!(hotkeys.flush().is_empty());
}

#[test]
fn user_binding_overrides_default() {
    let mut hotkeys = matcher(&[("new-tab", &["Ctrl-Alt-N"])]);
    assert_eq!(
        hotkeys.press(chord("Ctrl-Alt-N")),
        HotkeyResult::Matched("new-tab".to_owned())
    );
    assert_eq!(
        hotkeys.press(chord("Ctrl-Shift-T")),
        HotkeyResult::Passthrough(vec![chord("Ctrl-Shift-T")])
    );
}

#[test]
fn empty_binding_disables_action() {
    let mut hotkeys = matcher(&[("close-tab", &[])]);
    assert_eq!(
        hotkeys.press(chord("Ctrl-Shift-W")),
        HotkeyResult::Passthrough(vec![chord("Ctrl-Shift-W")])
    );
}

#[test]
fn defaults_match_tabby_linux() {
    for (id, keys) in [
        ("new-tab", &["Ctrl-Shift-T"][..]),
        ("close-tab", &["Ctrl-Shift-W"]),
        ("split-right", &["Ctrl-Shift-S"]),
        ("split-bottom", &["Ctrl-Shift-D"]),
        ("command-selector", &["Ctrl-Shift-P"]),
        ("profile-selector", &["Ctrl-Shift-E"]),
        ("pane-nav-left", &["Ctrl-Alt-Left"]),
        ("tab-10", &["Alt-0"]),
        ("paste", &["Ctrl-Shift-V", "Shift-Insert"]),
        ("settings", &["Ctrl-,"]),
    ] {
        assert_eq!(action(id).unwrap().keys, keys, "{id}");
    }
    assert!(actions().iter().all(|entry| !entry.title.contains('{')));
    assert!(
        actions()
            .iter()
            .all(|entry| entry.keys.iter().all(|key| parse_sequence(key).is_some())),
        "unparsable default"
    );
}

#[test]
fn shell_editing_keys_are_not_intercepted() {
    let mut hotkeys = matcher(&[]);
    for key in ["Ctrl-C", "Home", "End", "Left", "Backspace"] {
        assert_eq!(
            hotkeys.press(chord(key)),
            HotkeyResult::Passthrough(vec![chord(key)]),
            "{key}"
        );
    }
}

#[test]
fn chord_text_round_trips() {
    for text in ["Ctrl-Shift-T", "Alt-PageUp", "Ctrl--", "F11", "Ctrl-,"] {
        let parsed = chord(text);
        assert_eq!(Chord::parse(&parsed.to_text()).unwrap(), parsed, "{text}");
    }
    assert_eq!(chord("ctrl-shift-t").to_text(), "Ctrl-Shift-T");
}

#[test]
fn tabby_line_editing_keys_are_bound() {
    let mut hotkeys = matcher(&[]);
    for (key, id) in [
        ("Ctrl-Left", "previous-word"),
        ("Ctrl-Right", "next-word"),
        ("Ctrl-Backspace", "delete-previous-word"),
        ("Ctrl-Shift-Backspace", "delete-line"),
        ("Ctrl-Delete", "delete-next-word"),
        ("Alt-Shift-Enter", "insert-new-line"),
    ] {
        assert_eq!(
            hotkeys.press(chord(key)),
            HotkeyResult::Matched(id.into()),
            "{key}"
        );
    }
}

/// Tabby's `restart-ssh-session`, `restart-telnet-session` and `restart-serial-session`, with
/// Tabby's labels and no default key.
#[test]
fn restart_hotkeys_exist_unbound() {
    for (id, title) in [
        ("restart-ssh-session", "Restart current SSH session"),
        ("restart-telnet-session", "Restart current Telnet session"),
        ("restart-serial-session", "Restart current serial session"),
    ] {
        let found = action(id).unwrap_or_else(|| panic!("{id} is missing"));
        assert_eq!(found.title, title);
        assert!(found.keys.is_empty(), "{id} has no default key");
        assert!(actions().iter().any(|entry| entry.id == id));
    }
}
