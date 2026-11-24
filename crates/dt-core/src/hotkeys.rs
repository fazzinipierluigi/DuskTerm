//! Configurable hotkeys, including multi-chord sequences.

use crate::commands::actions;
use std::collections::{BTreeMap, HashMap};

/// One key press with modifiers. Keys are lowercase.
#[allow(clippy::struct_excessive_bools, reason = "one flag per modifier key")]
#[derive(Clone, Debug, Default, Eq, Hash, PartialEq)]
pub struct Chord {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    pub meta: bool,
    pub key: String,
}

impl Chord {
    /// Parses Tabby's syntax, such as `Ctrl-Shift-T` or `Ctrl--`.
    #[must_use]
    pub fn parse(text: &str) -> Option<Self> {
        let mut chord = Self::default();
        let mut rest = text;
        while let Some((head, tail)) = rest.split_once('-') {
            if tail.is_empty() {
                // A trailing dash is the key itself only after a modifier, as in `Ctrl--`.
                if head.is_empty() {
                    rest = "-";
                    break;
                }
                return None;
            }
            match head.to_ascii_lowercase().as_str() {
                "ctrl" | "control" => chord.ctrl = true,
                "alt" | "option" | "⌥" => chord.alt = true,
                "shift" | "⇧" => chord.shift = true,
                "meta" | "cmd" | "super" | "⌘" => chord.meta = true,
                "" => {
                    rest = "-";
                    break;
                }
                _ => return None,
            }
            rest = tail;
        }
        if rest.is_empty() {
            return None;
        }
        chord.key = rest.to_lowercase();
        Some(chord)
    }
}

impl Chord {
    /// Formats the chord in the syntax accepted by [`Chord::parse`].
    #[must_use]
    pub fn to_text(&self) -> String {
        let mut text = String::new();
        for (held, name) in [
            (self.ctrl, "Ctrl-"),
            (self.alt, "Alt-"),
            (self.shift, "Shift-"),
            (self.meta, "Meta-"),
        ] {
            if held {
                text.push_str(name);
            }
        }
        let mut characters = self.key.chars();
        if let Some(first) = characters.next() {
            text.extend(first.to_uppercase());
            text.push_str(characters.as_str());
        }
        text
    }
}

/// Parses a space-separated key sequence.
#[must_use]
pub fn parse_sequence(text: &str) -> Option<Vec<Chord>> {
    let sequence: Option<Vec<Chord>> = text.split_whitespace().map(Chord::parse).collect();
    sequence.filter(|chords| !chords.is_empty())
}

/// Effective bindings: defaults with user overrides applied.
#[derive(Clone, Debug, Default)]
pub struct HotkeyMap {
    sequences: HashMap<Vec<Chord>, String>,
}

impl HotkeyMap {
    /// Builds the map. A user entry replaces all default keys of that action.
    #[must_use]
    pub fn from_config(user: &BTreeMap<String, Vec<String>>) -> Self {
        let mut sequences = HashMap::new();
        for action in actions() {
            if !user.contains_key(action.id) {
                for key in action.keys {
                    if let Some(sequence) = parse_sequence(key) {
                        sequences.insert(sequence, action.id.to_owned());
                    }
                }
            }
        }
        for (id, keys) in user {
            for key in keys {
                if let Some(sequence) = parse_sequence(key) {
                    sequences.insert(sequence, id.clone());
                } else {
                    tracing::warn!(%id, %key, "ignoring invalid hotkey");
                }
            }
        }
        Self { sequences }
    }

    fn is_prefix(&self, pending: &[Chord]) -> bool {
        self.sequences
            .keys()
            .any(|sequence| sequence.len() > pending.len() && sequence.starts_with(pending))
    }
}

/// Outcome of a key press.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HotkeyResult {
    Matched(String),
    Pending,
    /// These keys belong to the terminal, in order.
    Passthrough(Vec<Chord>),
}

/// Tracks a partially typed sequence.
#[derive(Clone, Debug, Default)]
pub struct HotkeyMatcher {
    map: HotkeyMap,
    pending: Vec<Chord>,
}

impl HotkeyMatcher {
    #[must_use]
    pub const fn new(map: HotkeyMap) -> Self {
        Self {
            map,
            pending: Vec::new(),
        }
    }

    /// Replaces the bindings and drops any partial sequence.
    pub fn set_map(&mut self, map: HotkeyMap) {
        self.map = map;
        self.pending.clear();
    }

    /// Handles a key press.
    pub fn press(&mut self, chord: Chord) -> HotkeyResult {
        self.pending.push(chord);
        if let Some(id) = self.map.sequences.get(&self.pending) {
            let id = id.clone();
            self.pending.clear();
            return HotkeyResult::Matched(id);
        }
        if self.map.is_prefix(&self.pending) {
            return HotkeyResult::Pending;
        }
        HotkeyResult::Passthrough(std::mem::take(&mut self.pending))
    }

    /// Abandons a partial sequence, returning its keys for the terminal.
    pub fn flush(&mut self) -> Vec<Chord> {
        std::mem::take(&mut self.pending)
    }
}
