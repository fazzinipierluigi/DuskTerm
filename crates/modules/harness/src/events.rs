//! Harness hook and notify payloads, decoded into [`HarnessEvent`]s.
//!
//! Only payloads the harness's official docs describe are read (`docs/harnesses.md` lists the
//! pages): Claude Code's hooks and status line JSON, Codex's `notify` argument, `OpenCode`'s
//! plugin events (its V2 event schema) and Gemini CLI's hooks. pi and `DeepSeek` Harness
//! document no command hook with a JSON payload: [`HarnessError::Unavailable`].
//!
//! The payloads come from programs on the user's machine and are untrusted: their size is
//! capped before parsing, unknown fields and events are ignored, and texts lose control
//! characters and are cut to a short length.

use std::path::Path;

use serde_json::Value;

use crate::Harness;

/// A payload larger than this is refused unparsed. Claude Code's `Stop` input carries the last
/// assistant message, so the cap is generous.
pub const MAX_PAYLOAD: usize = 1 << 20;

/// The longest notice text kept, in characters.
const MAX_TEXT: usize = 200;

/// What a harness told `DuskTerm`.
#[derive(Clone, Debug, PartialEq)]
pub enum HarnessEvent {
    /// Token and cost figures. Claude Code's are the tokens in the context window and the
    /// session's estimated cost; `OpenCode`'s are the session's usage.
    Usage {
        input_tokens: Option<u64>,
        output_tokens: Option<u64>,
        cost_usd: Option<f64>,
        model: Option<String>,
    },
    SessionStart,
    SessionEnd,
    /// Something to show the user.
    Notify {
        title: String,
        body: String,
    },
    /// The harness waits for the user (a permission prompt, an idle prompt).
    NeedsInput(String),
}

/// Why a payload gave no events.
#[derive(Debug, thiserror::Error)]
pub enum HarnessError {
    /// The harness documents no hook or notify payload.
    #[error("not available: {0} documents no hook payload")]
    Unavailable(&'static str),
    #[error("invalid hook payload: {0}")]
    Json(String),
    #[error("hook payload too large")]
    TooLarge,
}

/// The events in one payload of `harness`. An event this decoder has no use for gives no
/// event; text that is not a JSON object is an error.
///
/// # Errors
/// [`HarnessError::Unavailable`] for a harness without documented hooks,
/// [`HarnessError::TooLarge`] past [`MAX_PAYLOAD`], [`HarnessError::Json`] for anything but a
/// JSON object.
pub fn decode(harness: Harness, json: &str) -> Result<Vec<HarnessEvent>, HarnessError> {
    if !has_hooks(harness) {
        return Err(HarnessError::Unavailable(harness.name()));
    }
    if json.len() > MAX_PAYLOAD {
        return Err(HarnessError::TooLarge);
    }
    let value: Value =
        serde_json::from_str(json).map_err(|error| HarnessError::Json(error.to_string()))?;
    if !value.is_object() {
        return Err(HarnessError::Json("not a JSON object".to_owned()));
    }
    Ok(match harness {
        Harness::ClaudeCode => claude(&value),
        Harness::Codex => codex(&value),
        Harness::OpenCode => opencode(&value),
        Harness::Gemini => gemini(&value),
        Harness::Pi | Harness::DeepSeek => Vec::new(),
    })
}

/// Whether `harness` documents a hook or notify payload `DuskTerm` reads.
#[must_use]
pub const fn has_hooks(harness: Harness) -> bool {
    matches!(
        harness,
        Harness::ClaudeCode | Harness::Codex | Harness::OpenCode | Harness::Gemini
    )
}

fn text(value: &Value, pointer: &str) -> Option<String> {
    value
        .pointer(pointer)
        .and_then(Value::as_str)
        .map(clean)
        .filter(|text| !text.is_empty())
}

fn count(value: &Value, pointer: &str) -> Option<u64> {
    let found = value.pointer(pointer)?;
    found.as_u64().or_else(|| {
        // `OpenCode` types its counts as JSON numbers, which may come as `1200.0`.
        found
            .as_f64()
            .filter(|n| n.is_finite() && *n >= 0.0 && n.fract() == 0.0 && *n < 1e18)
            .map(|n| {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "a whole, non-negative number below 1e18"
                )]
                let whole = n as u64;
                whole
            })
    })
}

fn money(value: &Value, pointer: &str) -> Option<f64> {
    value
        .pointer(pointer)
        .and_then(Value::as_f64)
        .filter(|n| n.is_finite() && *n >= 0.0)
}

/// Control characters dropped, whitespace runs kept, cut at [`MAX_TEXT`] characters with `…`.
#[must_use]
pub fn clean(text: &str) -> String {
    let mut out: String = text
        .chars()
        .map(|c| if c == '\n' || c == '\t' { ' ' } else { c })
        .filter(|c| !c.is_control())
        .take(MAX_TEXT + 1)
        .collect();
    if out.chars().count() > MAX_TEXT {
        let cut = out
            .char_indices()
            .nth(MAX_TEXT)
            .map_or(out.len(), |(at, _)| at);
        out.truncate(cut);
        out.push('…');
    }
    out.trim().to_owned()
}

fn notify(harness: Harness, body: String) -> HarnessEvent {
    HarnessEvent::Notify {
        title: harness.name().to_owned(),
        body,
    }
}

/// Claude Code: a hook input names its `hook_event_name`; the status line input has none and
/// carries `model`, `cost` and `context_window`.
fn claude(value: &Value) -> Vec<HarnessEvent> {
    match value.get("hook_event_name").and_then(Value::as_str) {
        Some("Notification") => {
            let Some(message) = text(value, "/message") else {
                return Vec::new();
            };
            let mut events = vec![HarnessEvent::Notify {
                title: text(value, "/title")
                    .unwrap_or_else(|| Harness::ClaudeCode.name().to_owned()),
                body: message.clone(),
            }];
            if matches!(
                value.get("notification_type").and_then(Value::as_str),
                Some("permission_prompt" | "idle_prompt")
            ) {
                events.push(HarnessEvent::NeedsInput(message));
            }
            events
        }
        Some("SessionStart") => vec![HarnessEvent::SessionStart],
        Some("SessionEnd") => vec![HarnessEvent::SessionEnd],
        None if value.get("model").is_some()
            || value.get("cost").is_some()
            || value.get("context_window").is_some() =>
        {
            vec![HarnessEvent::Usage {
                input_tokens: count(value, "/context_window/total_input_tokens"),
                output_tokens: count(value, "/context_window/total_output_tokens"),
                cost_usd: money(value, "/cost/total_cost_usd"),
                model: text(value, "/model/display_name").or_else(|| text(value, "/model/id")),
            }]
        }
        Some(_) | None => Vec::new(),
    }
}

/// Codex `notify`: `{"type": "agent-turn-complete", "last-assistant-message": …}`.
fn codex(value: &Value) -> Vec<HarnessEvent> {
    match value.get("type").and_then(Value::as_str) {
        Some("agent-turn-complete") => vec![notify(
            Harness::Codex,
            text(value, "/last-assistant-message").unwrap_or_else(|| "Turn complete".to_owned()),
        )],
        _ => Vec::new(),
    }
}

/// `OpenCode` V2 events: `{"type": …, "data": {…}}`.
fn opencode(value: &Value) -> Vec<HarnessEvent> {
    match value.get("type").and_then(Value::as_str) {
        Some("session.usage.updated") => vec![HarnessEvent::Usage {
            input_tokens: count(value, "/data/tokens/input"),
            output_tokens: count(value, "/data/tokens/output"),
            cost_usd: money(value, "/data/cost"),
            model: None,
        }],
        Some("session.created") => vec![HarnessEvent::SessionStart],
        Some("session.deleted") => vec![HarnessEvent::SessionEnd],
        Some("session.idle") => vec![notify(Harness::OpenCode, "Session idle".to_owned())],
        Some("permission.asked") => {
            let message = text(value, "/data/message")
                .or_else(|| text(value, "/data/action"))
                .unwrap_or_else(|| "Permission asked".to_owned());
            vec![
                notify(Harness::OpenCode, message.clone()),
                HarnessEvent::NeedsInput(message),
            ]
        }
        _ => Vec::new(),
    }
}

/// Gemini CLI hooks: `hook_event_name` with the base fields.
fn gemini(value: &Value) -> Vec<HarnessEvent> {
    match value.get("hook_event_name").and_then(Value::as_str) {
        Some("Notification") => {
            let Some(message) = text(value, "/message") else {
                return Vec::new();
            };
            let mut events = vec![notify(Harness::Gemini, message.clone())];
            if value.get("notification_type").and_then(Value::as_str) == Some("ToolPermission") {
                events.push(HarnessEvent::NeedsInput(message));
            }
            events
        }
        Some("SessionStart") => vec![HarnessEvent::SessionStart],
        Some("SessionEnd") => vec![HarnessEvent::SessionEnd],
        _ => Vec::new(),
    }
}

/// How to have a harness send its events to `DuskTerm`: text for the user to add to the
/// harness's own config. `DuskTerm` never writes it there.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HookSetup {
    Snippet { file_hint: String, text: String },
    Unavailable,
}

/// The hook configuration that runs `duskterm harness-event --harness <id>` on `harness`'s
/// documented events.
#[must_use]
pub fn hook_setup(harness: Harness, duskterm: &Path) -> HookSetup {
    let program = duskterm.to_string_lossy();
    let command = format!(
        "{} harness-event --harness {}",
        dt_module_api::shell::quote(&program),
        harness.id()
    );
    let hook = |event: &str, extra: &[(&str, Value)]| {
        let mut handler = serde_json::Map::new();
        for (key, value) in extra {
            handler.insert((*key).to_owned(), value.clone());
        }
        handler.insert("type".to_owned(), Value::from("command"));
        handler.insert("command".to_owned(), Value::from(command.clone()));
        (
            event.to_owned(),
            serde_json::json!([{ "hooks": [Value::Object(handler)] }]),
        )
    };
    match harness {
        Harness::ClaudeCode => {
            let hooks: serde_json::Map<String, Value> =
                ["Notification", "SessionStart", "SessionEnd"]
                    .into_iter()
                    .map(|event| hook(event, &[]))
                    .collect();
            let settings = serde_json::json!({
                "statusLine": {"type": "command", "command": command},
                "hooks": hooks,
            });
            snippet("~/.claude/settings.json", &settings)
        }
        Harness::Gemini => {
            let hooks: serde_json::Map<String, Value> =
                ["Notification", "SessionStart", "SessionEnd"]
                    .into_iter()
                    .map(|event| hook(event, &[("name", Value::from("duskterm"))]))
                    .collect();
            snippet(
                "~/.gemini/settings.json",
                &serde_json::json!({ "hooks": hooks }),
            )
        }
        Harness::Codex => HookSetup::Snippet {
            file_hint: "~/.codex/config.toml".to_owned(),
            text: format!(
                "notify = [{}, \"harness-event\", \"--harness\", \"codex\"]",
                toml_string(&program)
            ),
        },
        Harness::OpenCode => HookSetup::Snippet {
            file_hint: "~/.config/opencode/plugins/duskterm/index.ts".to_owned(),
            text: opencode_plugin(&program),
        },
        Harness::Pi | Harness::DeepSeek => HookSetup::Unavailable,
    }
}

fn snippet(file_hint: &str, value: &Value) -> HookSetup {
    HookSetup::Snippet {
        file_hint: file_hint.to_owned(),
        text: serde_json::to_string_pretty(value).unwrap_or_default(),
    }
}

/// A TOML basic string.
fn toml_string(text: &str) -> String {
    let mut out = String::with_capacity(text.len() + 2);
    out.push('"');
    for c in text.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if c.is_control() => {
                use std::fmt::Write as _;
                let _ = write!(out, "\\u{:04X}", u32::from(c));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

/// An `OpenCode` server plugin: `Plugin.define` and `ctx.event.subscribe` as its plugin docs
/// write them, and Node's `child_process` (which `OpenCode`'s Bun runtime provides) to pass
/// each event to `duskterm harness-event` on stdin.
fn opencode_plugin(program: &str) -> String {
    let program = serde_json::to_string(program).unwrap_or_default();
    format!(
        r#"import {{ Plugin }} from "@opencode/plugin"
import {{ spawnSync }} from "node:child_process"

const WANTED = ["session.usage.updated", "session.created", "session.deleted", "session.idle", "permission.asked"]

export default Plugin.define({{
  id: "duskterm",
  async setup(ctx) {{
    const controller = new AbortController()
    void (async () => {{
      for await (const event of ctx.event.subscribe({{ types: WANTED, signal: controller.signal }})) {{
        spawnSync({program}, ["harness-event", "--harness", "opencode"], {{ input: JSON.stringify(event), timeout: 2000 }})
      }}
    }})()
    return () => controller.abort()
  }},
}})"#
    )
}
