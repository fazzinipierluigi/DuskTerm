//! Hook and notify payloads, recorded from each harness's official docs (sources in
//! `docs/harnesses.md`), decoded into `DuskTerm` harness events.
#![allow(clippy::unwrap_used, clippy::float_cmp, clippy::assert_is_empty)]

use std::path::Path;

use dt_mod_harness::{HarnessError, HarnessEvent, HookSetup, decode, hook_setup};

/// code.claude.com/docs/en/hooks, "Notification input".
const CLAUDE_NOTIFICATION: &str = r#"{
  "session_id": "abc123",
  "transcript_path": "/Users/.../.claude/projects/.../00893aaf-19fa-41d2-8238-13269b9b3ca0.jsonl",
  "cwd": "/Users/...",
  "hook_event_name": "Notification",
  "message": "Claude needs your permission",
  "notification_type": "permission_prompt"
}"#;

/// code.claude.com/docs/en/hooks, "`SessionStart` input".
const CLAUDE_SESSION_START: &str = r#"{
  "session_id": "abc123",
  "transcript_path": "/Users/.../.claude/projects/.../00893aaf-19fa-41d2-8238-13269b9b3ca0.jsonl",
  "cwd": "/Users/...",
  "hook_event_name": "SessionStart",
  "source": "resume",
  "model": "claude-opus-5",
  "seconds_since_last_response": 5400,
  "context_tokens": 182340,
  "prompt_cache_likely_expired": true,
  "estimated_cache_write_usd": 1.1396
}"#;

/// code.claude.com/docs/en/hooks, "`SessionEnd` input".
const CLAUDE_SESSION_END: &str = r#"{
  "session_id": "abc123",
  "transcript_path": "/Users/.../.claude/projects/.../00893aaf-19fa-41d2-8238-13269b9b3ca0.jsonl",
  "cwd": "/Users/...",
  "hook_event_name": "SessionEnd",
  "reason": "other"
}"#;

/// code.claude.com/docs/en/statusline, "Full JSON schema" (the fields this decoder reads, as
/// the docs give them; the rest of the example is left out).
const CLAUDE_STATUSLINE: &str = r#"{
  "cwd": "/current/working/directory",
  "session_id": "abc123...",
  "session_name": "my-session",
  "transcript_path": "/path/to/transcript.jsonl",
  "model": {
    "id": "claude-opus-5-5",
    "display_name": "Opus"
  },
  "version": "2.1.90",
  "cost": {
    "total_cost_usd": 0.01234,
    "total_duration_ms": 45000,
    "total_api_duration_ms": 2300,
    "total_lines_added": 156,
    "total_lines_removed": 23
  },
  "context_window": {
    "total_input_tokens": 15500,
    "total_output_tokens": 1200,
    "context_window_size": 200000,
    "used_percentage": 8,
    "remaining_percentage": 92,
    "current_usage": {
      "input_tokens": 8500,
      "output_tokens": 1200,
      "cache_creation_input_tokens": 5000,
      "cache_read_input_tokens": 2000
    }
  },
  "exceeds_200k_tokens": false
}"#;

/// The statusline's own test input from the same page ("Test with mock input").
const CLAUDE_STATUSLINE_MOCK: &str = r#"{"model":{"display_name":"Opus"},"workspace":{"current_dir":"/home/user/project"},"context_window":{"used_percentage":25},"session_id":"test-session-abc"}"#;

/// learn.chatgpt.com/docs/config-file/config-advanced, `notify`: one JSON argument with
/// `type`, `thread-id`, `turn-id`, `cwd`, `input-messages`, `last-assistant-message`.
const CODEX_TURN: &str = r#"{"type":"agent-turn-complete","thread-id":"b5f6c1c2-1111-2222-3333-444455556666","turn-id":"12345","cwd":"/home/user/project","input-messages":["Rename foo to bar"],"last-assistant-message":"Rename complete and verified cargo build succeeds."}"#;

/// opencode.ai/docs/openapi.json, `session.usage.updated` and `session.idle` (`V2Event`).
const OPENCODE_USAGE: &str = r#"{"id":"evt_1","created":1764100000000,"type":"session.usage.updated","location":{"directory":"/home/user/project"},"data":{"sessionID":"ses_1","cost":0.42,"tokens":{"input":1200,"output":340,"reasoning":0,"cache":{"read":0,"write":0}}}}"#;
const OPENCODE_IDLE: &str = r#"{"id":"evt_2","created":1764100000001,"type":"session.idle","location":{"directory":"/home/user/project"},"data":{"sessionID":"ses_1"}}"#;
const OPENCODE_PERMISSION: &str = r#"{"id":"evt_3","created":1764100000002,"type":"permission.asked","data":{"id":"per_1","sessionID":"ses_1","action":"bash","resources":["rm -rf build"],"message":"Run rm -rf build?"}}"#;

/// github.com/google-gemini/gemini-cli docs/hooks/reference.md, base input plus `Notification`.
const GEMINI_NOTIFICATION: &str = r#"{"session_id":"s1","transcript_path":"/tmp/t.json","cwd":"/home/user/project","hook_event_name":"Notification","timestamp":"2026-11-26T10:00:00Z","notification_type":"ToolPermission","message":"Allow run_shell_command?","details":{"tool":"run_shell_command"}}"#;

#[test]
fn claude_hook_json_decodes() {
    use dt_mod_harness::Harness::ClaudeCode;
    assert_eq!(
        decode(ClaudeCode, CLAUDE_NOTIFICATION).unwrap(),
        [
            HarnessEvent::Notify {
                title: "Claude Code".to_owned(),
                body: "Claude needs your permission".to_owned(),
            },
            HarnessEvent::NeedsInput("Claude needs your permission".to_owned()),
        ]
    );
    assert_eq!(
        decode(ClaudeCode, CLAUDE_SESSION_START).unwrap(),
        [HarnessEvent::SessionStart]
    );
    assert_eq!(
        decode(ClaudeCode, CLAUDE_SESSION_END).unwrap(),
        [HarnessEvent::SessionEnd]
    );
    assert_eq!(
        decode(ClaudeCode, CLAUDE_STATUSLINE).unwrap(),
        [HarnessEvent::Usage {
            input_tokens: Some(15500),
            output_tokens: Some(1200),
            cost_usd: Some(0.01234),
            model: Some("Opus".to_owned()),
        }]
    );
    // Early in a session the docs' mock has no cost or token totals: they stay unknown.
    assert_eq!(
        decode(ClaudeCode, CLAUDE_STATUSLINE_MOCK).unwrap(),
        [HarnessEvent::Usage {
            input_tokens: None,
            output_tokens: None,
            cost_usd: None,
            model: Some("Opus".to_owned()),
        }]
    );
    // A hook event this decoder has no use for is no event, not an error.
    let stop = r#"{"session_id":"abc123","hook_event_name":"Stop","stop_hook_active":true}"#;
    assert_eq!(decode(ClaudeCode, stop).unwrap(), []);
    assert!(matches!(
        decode(ClaudeCode, "{not json"),
        Err(HarnessError::Json(_))
    ));
    assert!(matches!(
        decode(ClaudeCode, "[1, 2]"),
        Err(HarnessError::Json(_))
    ));
}

#[test]
fn codex_notify_decodes() {
    use dt_mod_harness::Harness::Codex;
    assert_eq!(
        decode(Codex, CODEX_TURN).unwrap(),
        [HarnessEvent::Notify {
            title: "Codex".to_owned(),
            body: "Rename complete and verified cargo build succeeds.".to_owned(),
        }]
    );
    let bare = r#"{"type":"agent-turn-complete","thread-id":"t","turn-id":"1","cwd":"/"}"#;
    assert_eq!(
        decode(Codex, bare).unwrap(),
        [HarnessEvent::Notify {
            title: "Codex".to_owned(),
            body: "Turn complete".to_owned(),
        }]
    );
    let other = r#"{"type":"something-new"}"#;
    assert_eq!(decode(Codex, other).unwrap(), []);
    // A long last message is cut at a character boundary.
    let long = format!(
        r#"{{"type":"agent-turn-complete","last-assistant-message":"{}"}}"#,
        "é".repeat(400)
    );
    let events = decode(Codex, &long).unwrap();
    let HarnessEvent::Notify { body, .. } = &events[0] else {
        panic!("{events:?}")
    };
    assert!(body.chars().count() <= 201, "{}", body.len());
    assert!(body.ends_with('…'));
}

#[test]
fn opencode_and_gemini_events_decode() {
    use dt_mod_harness::Harness::{Gemini, OpenCode};
    assert_eq!(
        decode(OpenCode, OPENCODE_USAGE).unwrap(),
        [HarnessEvent::Usage {
            input_tokens: Some(1200),
            output_tokens: Some(340),
            cost_usd: Some(0.42),
            model: None,
        }]
    );
    assert_eq!(
        decode(OpenCode, OPENCODE_IDLE).unwrap(),
        [HarnessEvent::Notify {
            title: "OpenCode".to_owned(),
            body: "Session idle".to_owned(),
        }]
    );
    assert_eq!(
        decode(OpenCode, OPENCODE_PERMISSION).unwrap(),
        [
            HarnessEvent::Notify {
                title: "OpenCode".to_owned(),
                body: "Run rm -rf build?".to_owned(),
            },
            HarnessEvent::NeedsInput("Run rm -rf build?".to_owned()),
        ]
    );
    assert_eq!(
        decode(Gemini, GEMINI_NOTIFICATION).unwrap(),
        [
            HarnessEvent::Notify {
                title: "Gemini CLI".to_owned(),
                body: "Allow run_shell_command?".to_owned(),
            },
            HarnessEvent::NeedsInput("Allow run_shell_command?".to_owned()),
        ]
    );
}

#[test]
fn unknown_harness_source_is_unavailable() {
    use dt_mod_harness::Harness::{ClaudeCode, Codex, DeepSeek, Gemini, OpenCode, Pi};
    for harness in [Pi, DeepSeek] {
        assert!(matches!(
            decode(harness, CLAUDE_NOTIFICATION),
            Err(HarnessError::Unavailable(_))
        ));
        assert_eq!(
            hook_setup(harness, Path::new("/usr/bin/duskterm")),
            HookSetup::Unavailable
        );
        assert_eq!(
            HarnessError::Unavailable(harness.name()).to_string(),
            format!(
                "not available: {} documents no hook payload",
                harness.name()
            )
        );
    }
    for harness in [ClaudeCode, Codex, OpenCode, Gemini] {
        let HookSetup::Snippet { file_hint, text } =
            hook_setup(harness, Path::new("/usr/bin/duskterm"))
        else {
            panic!("{harness:?} has documented hooks");
        };
        assert!(!file_hint.is_empty());
        assert!(
            text.contains("harness-event") && text.contains(harness.id()),
            "{harness:?}: {text}"
        );
    }
    // Too large a payload is refused before it is parsed.
    let huge = format!(
        r#"{{"message":"{}"}}"#,
        "x".repeat(dt_mod_harness::MAX_PAYLOAD)
    );
    assert!(matches!(
        decode(ClaudeCode, &huge),
        Err(HarnessError::TooLarge)
    ));
}

#[test]
fn hook_snippets_are_exact() {
    use dt_mod_harness::Harness::{ClaudeCode, Codex};
    let dt = Path::new("/opt/dusk term/duskterm");
    let HookSetup::Snippet { file_hint, text } = hook_setup(Codex, dt) else {
        panic!()
    };
    assert_eq!(file_hint, "~/.codex/config.toml");
    assert_eq!(
        text,
        r#"notify = ["/opt/dusk term/duskterm", "harness-event", "--harness", "codex"]"#
    );
    let HookSetup::Snippet { file_hint, text } = hook_setup(ClaudeCode, dt) else {
        panic!()
    };
    assert_eq!(file_hint, "~/.claude/settings.json");
    let parsed: serde_json::Value = serde_json::from_str(&text).unwrap();
    let command = "'/opt/dusk term/duskterm' harness-event --harness claude-code";
    assert_eq!(parsed["statusLine"]["type"], "command");
    assert_eq!(parsed["statusLine"]["command"], command);
    for event in ["Notification", "SessionStart", "SessionEnd"] {
        assert_eq!(
            parsed["hooks"][event][0]["hooks"][0]["command"], command,
            "{event}"
        );
        assert_eq!(parsed["hooks"][event][0]["hooks"][0]["type"], "command");
    }
}
