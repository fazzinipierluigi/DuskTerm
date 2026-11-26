//! AI harness sessions: hook events forwarded by `duskterm harness-event`, the usage figures
//! the stats bar shows for the focused pane, notices in the pane, and "AI harnesses: Session
//! events", which lists the events and notices of this run.
//!
//! Nothing is kept while the module is off: events that arrive then are dropped, and the log
//! allocates only when the first event arrives. The log is bounded.
//!
//! Events arrive over the MCP server's Unix socket: without it (Windows, or a build without
//! `mcp-server`) the log only holds terminal notices, and without `stats` no bar reads it.
#![cfg_attr(
    not(all(unix, feature = "mcp-server", feature = "stats")),
    allow(dead_code)
)]

use std::collections::{HashMap, VecDeque};
use std::time::Instant;

use dt_core::i18n::tr;
use dt_mod_harness::{Harness, HarnessEvent};
use gpui::{Context, Entity, Window};

use crate::palette::{PaletteItem, PaletteKind};
use crate::pane::TerminalPane;
use crate::workspace::Workspace;

/// Events kept for the panel; older ones are dropped.
const MAX_ENTRIES: usize = 200;
/// Sessions kept, one per pane that sent events.
const MAX_SESSIONS: usize = 64;

/// One pane's harness session.
#[derive(Clone, Debug)]
struct Session {
    harness: Harness,
    started: Instant,
    ended: Option<Instant>,
    input_tokens: Option<u64>,
    output_tokens: Option<u64>,
    cost_usd: Option<f64>,
    model: Option<String>,
}

impl Session {
    const fn new(harness: Harness, now: Instant) -> Self {
        Self {
            harness,
            started: now,
            ended: None,
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            model: None,
        }
    }
}

/// What the stats bar shows for a pane's session.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Figures {
    pub(crate) tokens: Option<u64>,
    pub(crate) cost_usd: Option<f64>,
    pub(crate) session_s: Option<u64>,
}

/// One row of the panel.
#[derive(Clone, Debug)]
struct Entry {
    at: Instant,
    pane: String,
    /// `None` for a notice the terminal output asked for (OSC 9 or 777).
    harness: Option<Harness>,
    kind: &'static str,
    text: String,
}

/// The sessions and events of this run.
#[derive(Default)]
pub(crate) struct HarnessLog {
    sessions: HashMap<String, Session>,
    entries: VecDeque<Entry>,
}

impl HarnessLog {
    fn push(&mut self, entry: Entry) {
        if self.entries.len() == MAX_ENTRIES {
            self.entries.pop_front();
        }
        self.entries.push_back(entry);
    }

    /// Records `events` of `harness` from `pane`, and returns the notices to show.
    pub(crate) fn apply(
        &mut self,
        harness: Harness,
        pane: &str,
        events: Vec<HarnessEvent>,
        now: Instant,
    ) -> Vec<(String, String)> {
        let mut notices = Vec::new();
        if !self.sessions.contains_key(pane) && self.sessions.len() >= MAX_SESSIONS {
            // The oldest session makes room.
            if let Some(oldest) = self
                .sessions
                .iter()
                .min_by_key(|(_, session)| session.started)
                .map(|(key, _)| key.clone())
            {
                self.sessions.remove(&oldest);
            }
        }
        for event in events {
            // Only a start, or usage from another harness or after an end, begins a session;
            // a notice from another harness in the same pane leaves the figures alone.
            let fresh = match &event {
                HarnessEvent::SessionStart => true,
                HarnessEvent::Usage { .. } => self
                    .sessions
                    .get(pane)
                    .is_none_or(|s| s.harness != harness || s.ended.is_some()),
                _ => false,
            };
            if fresh {
                self.sessions
                    .insert(pane.to_owned(), Session::new(harness, now));
            }
            let session = self
                .sessions
                .get_mut(pane)
                .filter(|session| session.harness == harness);
            let (kind, text) = match event {
                HarnessEvent::SessionStart => ("Session started", String::new()),
                HarnessEvent::SessionEnd => {
                    if let Some(session) = session {
                        session.ended = Some(now);
                    }
                    ("Session ended", String::new())
                }
                HarnessEvent::Usage {
                    input_tokens,
                    output_tokens,
                    cost_usd,
                    model,
                } => {
                    let Some(session) = session else { continue };
                    session.input_tokens = input_tokens.or(session.input_tokens);
                    session.output_tokens = output_tokens.or(session.output_tokens);
                    session.cost_usd = cost_usd.or(session.cost_usd);
                    if model.is_some() {
                        session.model = model;
                    }
                    let figures = figures_of(session, now);
                    ("Usage", usage_text(&figures, session.model.as_deref()))
                }
                HarnessEvent::Notify { title, body } => {
                    let body = tr(&body).to_owned();
                    let text = if title.is_empty() {
                        body.clone()
                    } else {
                        format!("{title}: {body}")
                    };
                    notices.push((title, body));
                    ("Notification", text)
                }
                HarnessEvent::NeedsInput(text) => ("Waiting for input", text),
            };
            self.push(Entry {
                at: now,
                pane: pane.to_owned(),
                harness: Some(harness),
                kind,
                text,
            });
        }
        notices
    }

    /// The figures of `pane`'s session; `None` without one.
    pub(crate) fn figures(&self, pane: &str, now: Instant) -> Option<Figures> {
        self.sessions
            .get(pane)
            .map(|session| figures_of(session, now))
    }
}

fn figures_of(session: &Session, now: Instant) -> Figures {
    let tokens = match (session.input_tokens, session.output_tokens) {
        (None, None) => None,
        (input, output) => Some(input.unwrap_or(0).saturating_add(output.unwrap_or(0))),
    };
    let end = session.ended.unwrap_or(now);
    Figures {
        tokens,
        cost_usd: session.cost_usd,
        session_s: Some(end.saturating_duration_since(session.started).as_secs()),
    }
}

/// "16.7k tokens · $0.01 · Opus".
fn usage_text(figures: &Figures, model: Option<&str>) -> String {
    let mut parts = Vec::new();
    if let Some(tokens) = figures.tokens {
        parts.push(format!("{tokens} {}", tr("tokens")));
    }
    if let Some(cost) = figures.cost_usd {
        parts.push(format!("${cost:.2}"));
    }
    if let Some(model) = model {
        parts.push(model.to_owned());
    }
    parts.join(" · ")
}

/// Records a harness event for the real-key flows.
fn dump(line: &str) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_HARNESS") {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "{line}");
        }
    }
}

/// "12 s ago", "3 min ago", "2 h ago".
fn ago(at: Instant, now: Instant) -> String {
    let secs = now.saturating_duration_since(at).as_secs();
    if secs < 60 {
        format!("{secs} s")
    } else if secs < 3600 {
        format!("{} min", secs / 60)
    } else {
        format!("{} h", secs / 3600)
    }
}

impl Workspace {
    fn pane_by_id(&self, id: &str) -> Option<Entity<TerminalPane>> {
        self.all_panes()
            .into_iter()
            .find(|pane| crate::pane::pane_id(pane.entity_id()) == id)
    }

    /// A payload `duskterm harness-event` forwarded. Its pane is the one `DUSKTERM_PANE`
    /// named, else the focused one (Gemini CLI runs hooks with a cleaned environment).
    pub(crate) fn on_harness_event(
        &mut self,
        harness: &str,
        pane: Option<&str>,
        payload: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if !self.module_enabled(dt_mod_harness::ID) {
            return;
        }
        let Some(harness) = Harness::from_id(harness) else {
            tracing::debug!(harness, "harness event from an unknown harness");
            return;
        };
        let events = match dt_mod_harness::decode(harness, payload) {
            Ok(events) => events,
            Err(error) => {
                tracing::debug!(%error, harness = harness.id(), "harness event refused");
                dump(&format!("event-error {} {error}", harness.id()));
                return;
            }
        };
        let target = pane
            .and_then(|id| self.pane_by_id(id))
            .or_else(|| self.active_pane());
        let Some(target) = target else {
            return;
        };
        let id = crate::pane::pane_id(target.entity_id());
        dump(&format!("event {} pane={id} {events:?}", harness.id()));
        let notices = self.harness_log.apply(harness, &id, events, Instant::now());
        for (title, body) in notices {
            TerminalPane::notify_unfocused(&title, &body, window);
            target.update(cx, |pane, cx| pane.show_notice(title, body, cx));
        }
        #[cfg(feature = "stats")]
        self.refresh_stats_harness(cx);
    }

    /// A notice the terminal output asked for, kept for the panel while the module is on.
    pub(crate) fn log_terminal_notice(
        &mut self,
        pane: &Entity<TerminalPane>,
        title: &str,
        body: &str,
    ) {
        if !self.module_enabled(dt_mod_harness::ID) {
            return;
        }
        let text = match (title.is_empty(), body.is_empty()) {
            (false, false) => format!("{title}: {body}"),
            (false, true) => title.to_owned(),
            _ => body.to_owned(),
        };
        self.harness_log.push(Entry {
            at: Instant::now(),
            pane: crate::pane::pane_id(pane.entity_id()),
            harness: None,
            kind: "Notification",
            text,
        });
    }

    /// The figures of the focused pane's harness session, for the stats bar.
    #[cfg(feature = "stats")]
    pub(crate) fn harness_figures(&self) -> Option<Figures> {
        if !self.module_enabled(dt_mod_harness::ID) {
            return None;
        }
        let pane = self.active_pane()?;
        self.harness_log
            .figures(&crate::pane::pane_id(pane.entity_id()), Instant::now())
    }

    /// "AI harnesses: Session events": newest first.
    pub(crate) fn show_harness_events(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let now = Instant::now();
        let mut items: Vec<PaletteItem> = self
            .harness_log
            .entries
            .iter()
            .rev()
            .map(|entry| {
                let source = entry
                    .harness
                    .map_or_else(|| tr("Terminal").to_owned(), |h| h.name().to_owned());
                let title = if entry.text.is_empty() {
                    tr(entry.kind).to_owned()
                } else {
                    format!("{}: {}", tr(entry.kind), entry.text)
                };
                PaletteItem {
                    id: String::new(),
                    title,
                    detail: Some(format!(
                        "{source} · {} {} · {}",
                        tr("Pane"),
                        entry.pane,
                        tr_ago(&ago(entry.at, now))
                    )),
                }
            })
            .collect();
        if items.is_empty() {
            items.push(PaletteItem {
                id: String::new(),
                title: tr("No harness events yet").to_owned(),
                detail: Some(
                    tr("Set up a harness's hooks with \"Send events to DuskTerm\" in its actions")
                        .to_owned(),
                ),
            });
        }
        for item in &items {
            dump(&format!(
                "panel {}|{}",
                item.title,
                item.detail.as_deref().unwrap_or("")
            ));
        }
        self.open_overlay(PaletteKind::HarnessEvents, items, String::new(), window, cx);
    }
}

/// "12 s ago" through the catalog.
fn tr_ago(span: &str) -> String {
    dt_core::i18n::tr_with("{span} ago", &[("span", span)])
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used, clippy::float_cmp)]
    use super::*;
    use std::time::Duration;

    #[test]
    fn usage_accumulates_per_pane_and_a_new_session_resets_it() {
        let mut log = HarnessLog::default();
        let t0 = Instant::now();
        let usage = |input, output, cost| HarnessEvent::Usage {
            input_tokens: Some(input),
            output_tokens: Some(output),
            cost_usd: Some(cost),
            model: Some("Opus".to_owned()),
        };
        log.apply(
            Harness::ClaudeCode,
            "7",
            vec![HarnessEvent::SessionStart],
            t0,
        );
        log.apply(
            Harness::ClaudeCode,
            "7",
            vec![usage(15_500, 1_200, 0.012)],
            t0,
        );
        let figures = log.figures("7", t0 + Duration::from_secs(90)).unwrap();
        assert_eq!(figures.tokens, Some(16_700));
        assert_eq!(figures.cost_usd, Some(0.012));
        assert_eq!(figures.session_s, Some(90));
        assert_eq!(log.figures("8", t0), None);
        // A partial update keeps what it does not name.
        log.apply(
            Harness::ClaudeCode,
            "7",
            vec![HarnessEvent::Usage {
                input_tokens: None,
                output_tokens: Some(2_000),
                cost_usd: None,
                model: None,
            }],
            t0,
        );
        assert_eq!(log.figures("7", t0).unwrap().tokens, Some(17_500));
        // The end stops the clock; a new start resets the figures.
        log.apply(
            Harness::ClaudeCode,
            "7",
            vec![HarnessEvent::SessionEnd],
            t0 + Duration::from_secs(100),
        );
        assert_eq!(
            log.figures("7", t0 + Duration::from_secs(500))
                .unwrap()
                .session_s,
            Some(100)
        );
        log.apply(
            Harness::ClaudeCode,
            "7",
            vec![HarnessEvent::SessionStart],
            t0 + Duration::from_secs(600),
        );
        assert_eq!(
            log.figures("7", t0 + Duration::from_secs(600))
                .unwrap()
                .tokens,
            None
        );
    }

    #[test]
    fn notices_come_back_and_the_log_is_bounded() {
        let mut log = HarnessLog::default();
        let now = Instant::now();
        let notices = log.apply(
            Harness::Codex,
            "1",
            vec![HarnessEvent::Notify {
                title: "Codex".to_owned(),
                body: "Turn complete".to_owned(),
            }],
            now,
        );
        assert_eq!(notices, [("Codex".to_owned(), "Turn complete".to_owned())]);
        // A notice from another harness in the same pane keeps the session's figures.
        log.apply(
            Harness::ClaudeCode,
            "2",
            vec![HarnessEvent::Usage {
                input_tokens: Some(10),
                output_tokens: Some(5),
                cost_usd: None,
                model: None,
            }],
            now,
        );
        log.apply(
            Harness::Codex,
            "2",
            vec![HarnessEvent::Notify {
                title: "Codex".to_owned(),
                body: "done".to_owned(),
            }],
            now,
        );
        assert_eq!(log.figures("2", now).unwrap().tokens, Some(15));
        for _ in 0..MAX_ENTRIES + 50 {
            log.apply(Harness::Codex, "1", vec![HarnessEvent::SessionStart], now);
        }
        assert_eq!(log.entries.len(), MAX_ENTRIES);
        for pane in 0..MAX_SESSIONS + 10 {
            log.apply(
                Harness::Codex,
                &pane.to_string(),
                vec![HarnessEvent::SessionStart],
                now,
            );
        }
        assert!(log.sessions.len() <= MAX_SESSIONS);
    }
}
