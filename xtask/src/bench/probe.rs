//! Parser for the JSONL probe events emitted by benchmark targets.

use serde::Deserialize;
use thiserror::Error;

/// Kind of probe event.
#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "lowercase")]
pub enum EventKind {
    Ready,
    Input,
    Frame,
}

/// One probe event.
#[derive(Clone, Copy, Debug, Deserialize)]
pub struct ProbeEvent {
    pub event: EventKind,
    pub t_ns: u64,
    #[serde(default)]
    pub id: Option<u64>,
    /// Process that owns the terminal, when the target runs behind a wrapper.
    #[serde(default)]
    pub pid: Option<u32>,
}

/// A complete, valid probe recording.
#[derive(Clone, Debug)]
pub struct ProbeRun {
    pub events: Vec<ProbeEvent>,
}

/// Why a probe recording cannot be used.
#[derive(Debug, Error)]
pub enum ProbeError {
    #[error("probe has no ready event")]
    MissingReady,
    #[error("malformed probe line {line}: {message}")]
    Malformed { line: usize, message: String },
}

/// Parses a probe file, rejecting truncated or malformed lines.
///
/// # Errors
/// Returns [`ProbeError`] if a line is invalid or no `ready` event exists.
pub fn parse_probe(text: &str) -> Result<ProbeRun, ProbeError> {
    let mut events = Vec::new();
    for (index, line) in text.lines().enumerate() {
        let event = serde_json::from_str(line).map_err(|error| ProbeError::Malformed {
            line: index + 1,
            message: error.to_string(),
        })?;
        events.push(event);
    }
    if events
        .iter()
        .any(|event: &ProbeEvent| event.event == EventKind::Ready)
    {
        Ok(ProbeRun { events })
    } else {
        Err(ProbeError::MissingReady)
    }
}

/// Pairs each input with the first later frame and returns the delays.
#[must_use]
pub fn input_latencies_ns(run: &ProbeRun) -> Vec<u64> {
    let mut pending = Vec::new();
    let mut latencies = Vec::new();
    for event in &run.events {
        match event.event {
            EventKind::Input => pending.push(event.t_ns),
            EventKind::Frame => latencies.extend(
                pending
                    .drain(..)
                    .map(|input| event.t_ns.saturating_sub(input)),
            ),
            EventKind::Ready => {}
        }
    }
    latencies
}
