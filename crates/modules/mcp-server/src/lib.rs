//! `DuskTerm` mcp-server module: lets MCP clients (Claude Desktop, Cursor, ...) use the
//! terminal tools of the AI module, as the community plugin `tabby-mcp-server`.
//!
//! The client starts `duskterm mcp`, which bridges its stdio to the running app through a unix
//! socket in the user's runtime directory (mode 0700), so only the same user reaches it and
//! nothing listens on the network. Every command waits for the user's approval in `DuskTerm`.

use dt_module_api::{ActiveModule, CommandOutcome, Module, ModuleContext, ModuleManifest};
pub use serde_json::Value;
use serde_json::json;
use std::io::{BufRead, Write};
use std::path::PathBuf;

mod pipe;

pub use pipe::pipe_name;
#[cfg(windows)]
pub use pipe::{PipeListener, poke};

pub const ID: &str = "mcp-server";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "MCP server",
    description: "Let MCP clients such as Claude Desktop read terminals and run approved commands",
    depends_on: &[],
    activation: &[],
    commands: &[],
    default_enabled: false,
    estimated_kib: 64,
};

pub static MODULE: McpServer = McpServer;

pub struct McpServer;

struct Active;

impl Module for McpServer {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// The protocol version answered when the client asks for one this server does not know.
const PROTOCOL_VERSION: &str = "2025-06-18";

/// A tool's answer: its text, and whether it is an error.
pub type ToolAnswer = (String, bool);

fn error(id: &Value, code: i64, message: &str) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": message}})
}

fn result(id: &Value, result: &Value) -> Value {
    json!({"jsonrpc": "2.0", "id": id, "result": result})
}

/// Answers one JSON-RPC message. `call` runs a tool by name with its arguments. Notifications
/// get no answer.
pub fn respond(message: &Value, call: &mut dyn FnMut(&str, &Value) -> ToolAnswer) -> Option<Value> {
    let id = message.get("id")?.clone();
    let method = message
        .get("method")
        .and_then(Value::as_str)
        .unwrap_or_default();
    let params = message.get("params").cloned().unwrap_or(Value::Null);
    Some(match method {
        "initialize" => {
            let version = params
                .get("protocolVersion")
                .and_then(Value::as_str)
                .unwrap_or(PROTOCOL_VERSION);
            result(
                &id,
                &json!({
                    "protocolVersion": version,
                    "capabilities": {"tools": {}},
                    "serverInfo": {"name": "duskterm", "version": env!("CARGO_PKG_VERSION")},
                    "instructions": "Terminal tools of DuskTerm. Reading a pane and running a command each wait for the user's approval in DuskTerm.",
                }),
            )
        }
        "ping" => result(&id, &json!({})),
        "tools/list" => {
            let tools: Vec<Value> = dt_mod_ai::tools::tool_specs()
                .into_iter()
                .map(|spec| {
                    json!({
                        "name": spec.name,
                        "description": spec.description,
                        "inputSchema": spec.parameters,
                    })
                })
                .collect();
            result(&id, &json!({"tools": tools}))
        }
        "tools/call" => {
            let Some(name) = params.get("name").and_then(Value::as_str) else {
                return Some(error(&id, -32602, "missing tool name"));
            };
            let arguments = params
                .get("arguments")
                .cloned()
                .unwrap_or_else(|| json!({}));
            let (text, is_error) = call(name, &arguments);
            result(
                &id,
                &json!({"content": [{"type": "text", "text": text}], "isError": is_error}),
            )
        }
        _ => error(&id, -32601, "method not found"),
    })
}

/// Serves newline-delimited JSON-RPC until the client closes the stream.
///
/// # Errors
/// When the stream fails.
pub fn serve(
    reader: impl BufRead,
    mut writer: impl Write,
    call: &mut dyn FnMut(&str, &Value) -> ToolAnswer,
) -> std::io::Result<()> {
    for line in reader.lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        let answer = match serde_json::from_str::<Value>(&line) {
            Ok(message) => respond(&message, call),
            Err(_) => Some(error(&Value::Null, -32700, "parse error")),
        };
        if let Some(answer) = answer {
            writeln!(writer, "{answer}")?;
            writer.flush()?;
        }
    }
    Ok(())
}

/// Where the running app listens: `$XDG_RUNTIME_DIR/duskterm/mcp.sock`, or on macOS the
/// per-user `$TMPDIR`. `None` without a private runtime directory: a shared temporary
/// directory such as `/tmp` would let another user prepare the path first.
#[must_use]
pub fn socket_path() -> Option<PathBuf> {
    socket_path_in(
        std::env::var_os("XDG_RUNTIME_DIR"),
        cfg!(target_os = "macos")
            .then(|| std::env::var_os("TMPDIR"))
            .flatten(),
    )
}

fn socket_path_in(
    runtime: Option<std::ffi::OsString>,
    private_tmp: Option<std::ffi::OsString>,
) -> Option<PathBuf> {
    runtime
        .or(private_tmp)
        .filter(|dir| !dir.is_empty())
        .map(|dir| PathBuf::from(dir).join("duskterm").join("mcp.sock"))
}

/// Why there is no socket path, for logs and the bridge.
pub const NO_RUNTIME_DIR: &str =
    "XDG_RUNTIME_DIR is not set, so there is no private directory for the MCP socket";

/// `duskterm mcp`: copies stdin to the app's socket and the socket to stdout.
///
/// # Errors
/// When the app is not running with the module on, or a stream fails.
#[cfg(unix)]
pub fn bridge_stdio() -> std::io::Result<()> {
    use std::os::unix::net::UnixStream;
    let path = socket_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, NO_RUNTIME_DIR))?;
    let stream = UnixStream::connect(&path).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!(
                "DuskTerm is not listening at {}: start it and turn on the MCP server under Settings, Plugins ({error})",
                path.display()
            ),
        )
    })?;
    let mut to_app = stream.try_clone()?;
    let upstream = std::thread::spawn(move || {
        let _ = std::io::copy(&mut std::io::stdin().lock(), &mut to_app);
        let _ = to_app.shutdown(std::net::Shutdown::Write);
    });
    let mut from_app = stream;
    std::io::copy(&mut from_app, &mut std::io::stdout().lock())?;
    let _ = upstream.join();
    Ok(())
}

/// The method of a harness event line, which `duskterm harness-event` sends instead of an MCP
/// session.
pub const HARNESS_EVENT: &str = "duskterm/harnessEvent";

/// The largest hook payload `duskterm harness-event` forwards, as the harness module's cap.
pub const MAX_EVENT_PAYLOAD: usize = 1 << 20;

/// The longest first line the app reads: a payload escaped as a JSON string and its envelope.
pub const MAX_EVENT_LINE: usize = 2 * MAX_EVENT_PAYLOAD + 4096;

/// A harness event line, read back.
#[derive(Debug, Eq, PartialEq)]
pub struct EventLine {
    pub harness: String,
    pub pane: Option<String>,
    pub payload: String,
}

/// The line that carries a harness's hook `payload` from `pane` to the app.
#[must_use]
pub fn event_line(harness: &str, pane: Option<&str>, payload: &str) -> String {
    json!({
        "jsonrpc": "2.0",
        "method": HARNESS_EVENT,
        "params": {"harness": harness, "pane": pane, "payload": payload},
    })
    .to_string()
}

/// The event in `line`, when it is a harness event line; any other line (an MCP message) is
/// `None`. A pane id is digits only, so it cannot name anything else.
#[must_use]
pub fn harness_event(line: &str) -> Option<EventLine> {
    let message: Value = serde_json::from_str(line.trim_end()).ok()?;
    if message.get("method").and_then(Value::as_str) != Some(HARNESS_EVENT)
        || message.get("id").is_some()
    {
        return None;
    }
    let params = message.get("params")?;
    let harness = params.get("harness").and_then(Value::as_str)?;
    let payload = params.get("payload").and_then(Value::as_str)?;
    if harness.is_empty() || harness.len() > 32 || payload.len() > MAX_EVENT_PAYLOAD {
        return None;
    }
    let pane = params
        .get("pane")
        .and_then(Value::as_str)
        .filter(|pane| {
            !pane.is_empty() && pane.len() <= 20 && pane.bytes().all(|b| b.is_ascii_digit())
        })
        .map(str::to_owned);
    Some(EventLine {
        harness: harness.to_owned(),
        pane,
        payload: payload.to_owned(),
    })
}

/// `duskterm harness-event`: sends one hook payload to the running app and returns. Waits at
/// most a few seconds, so a harness never hangs on its hook.
///
/// # Errors
/// When the payload is too large, the app is not listening, or the write fails.
#[cfg(unix)]
pub fn send_harness_event(harness: &str, pane: Option<&str>, payload: &str) -> std::io::Result<()> {
    use std::os::unix::net::UnixStream;
    use std::time::Duration;
    if payload.len() > MAX_EVENT_PAYLOAD {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "hook payload too large",
        ));
    }
    let path = socket_path()
        .ok_or_else(|| std::io::Error::new(std::io::ErrorKind::NotFound, NO_RUNTIME_DIR))?;
    let mut stream = UnixStream::connect(&path).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!(
                "DuskTerm is not listening at {}: start it and turn on the MCP server under Settings, Plugins ({error})",
                path.display()
            ),
        )
    })?;
    stream.set_write_timeout(Some(Duration::from_secs(3)))?;
    writeln!(stream, "{}", event_line(harness, pane, payload))?;
    stream.flush()?;
    stream.shutdown(std::net::Shutdown::Write)
}

/// `duskterm harness-event` on Windows: as on Unix, through the app's named pipe
/// ([`pipe_name`]) instead of the socket.
///
/// # Errors
/// When the payload is too large, the app is not listening, or the write fails.
#[cfg(windows)]
pub fn send_harness_event(harness: &str, pane: Option<&str>, payload: &str) -> std::io::Result<()> {
    if payload.len() > MAX_EVENT_PAYLOAD {
        return Err(std::io::Error::new(
            std::io::ErrorKind::InvalidData,
            "hook payload too large",
        ));
    }
    let name = pipe_name();
    pipe::send_event_to(&name, &event_line(harness, pane, payload)).map_err(|error| {
        std::io::Error::new(
            error.kind(),
            format!(
                "DuskTerm is not listening at {name}: start it and turn on the MCP server under Settings, Plugins ({error})"
            ),
        )
    })
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn ask(message: &Value, calls: &mut Vec<(String, Value)>) -> Option<Value> {
        respond(message, &mut |name, args| {
            calls.push((name.to_owned(), args.clone()));
            ("done".to_owned(), false)
        })
    }

    #[test]
    fn harness_event_lines_round_trip() {
        let line = event_line("claude-code", Some("42"), "{\"a\":\"b\nc\"}");
        assert!(!line.contains('\n'));
        let event = harness_event(&format!("{line}\n")).unwrap();
        assert_eq!(event.harness, "claude-code");
        assert_eq!(event.pane.as_deref(), Some("42"));
        assert_eq!(event.payload, "{\"a\":\"b\nc\"}");
        // A pane id that is not digits is dropped; MCP messages are not events.
        let odd = event_line("codex", Some("../x"), "{}");
        assert_eq!(harness_event(&odd).unwrap().pane, None);
        assert!(harness_event(r#"{"jsonrpc":"2.0","id":1,"method":"initialize"}"#).is_none());
        assert!(
            harness_event(r#"{"jsonrpc":"2.0","id":1,"method":"duskterm/harnessEvent","params":{"harness":"x","payload":"{}"}}"#)
                .is_none()
        );
        assert!(harness_event("not json").is_none());
    }

    #[test]
    fn initialize_offers_tools() {
        let mut calls = Vec::new();
        let answer = ask(
            &json!({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {"protocolVersion": "2025-03-26"}}),
            &mut calls,
        )
        .unwrap();
        assert_eq!(answer["result"]["protocolVersion"], "2025-03-26");
        assert!(answer["result"]["capabilities"]["tools"].is_object());
        assert_eq!(answer["result"]["serverInfo"]["name"], "duskterm");
    }

    #[test]
    fn tools_are_the_ai_modules() {
        let answer = ask(
            &json!({"jsonrpc": "2.0", "id": 2, "method": "tools/list"}),
            &mut Vec::new(),
        )
        .unwrap();
        let names: Vec<&str> = answer["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|tool| tool["name"].as_str().unwrap())
            .collect();
        assert!(names.contains(&"list_panes"));
        assert!(names.contains(&"run_command"));
        assert!(answer["result"]["tools"][0]["inputSchema"].is_object());
    }

    #[test]
    fn tool_calls_reach_the_runner() {
        let mut calls = Vec::new();
        let answer = ask(
            &json!({"jsonrpc": "2.0", "id": 3, "method": "tools/call", "params": {"name": "run_command", "arguments": {"pane": "1", "command": "ls"}}}),
            &mut calls,
        )
        .unwrap();
        assert_eq!(calls[0].0, "run_command");
        assert_eq!(calls[0].1["command"], "ls");
        assert_eq!(answer["result"]["content"][0]["text"], "done");
        assert_eq!(answer["result"]["isError"], false);
    }

    #[test]
    fn notifications_and_unknown_methods() {
        let mut calls = Vec::new();
        assert!(
            ask(
                &json!({"jsonrpc": "2.0", "method": "notifications/initialized"}),
                &mut calls
            )
            .is_none()
        );
        let answer = ask(
            &json!({"jsonrpc": "2.0", "id": 4, "method": "resources/list"}),
            &mut calls,
        )
        .unwrap();
        assert_eq!(answer["error"]["code"], -32601);
    }

    #[test]
    fn the_socket_needs_a_private_directory() {
        assert_eq!(socket_path_in(None, None), None);
        assert_eq!(socket_path_in(Some("".into()), None), None);
        assert_eq!(
            socket_path_in(Some("/run/user/1000".into()), None),
            Some(PathBuf::from("/run/user/1000/duskterm/mcp.sock"))
        );
        assert_eq!(
            socket_path_in(None, Some("/var/folders/x/T".into())),
            Some(PathBuf::from("/var/folders/x/T/duskterm/mcp.sock"))
        );
    }

    #[test]
    fn serve_answers_line_by_line() {
        let input = b"{\"jsonrpc\":\"2.0\",\"id\":1,\"method\":\"ping\"}\nnot json\n";
        let mut output = Vec::new();
        serve(&input[..], &mut output, &mut |_, _| (String::new(), false)).unwrap();
        let lines: Vec<Value> = String::from_utf8(output)
            .unwrap()
            .lines()
            .map(|line| serde_json::from_str(line).unwrap())
            .collect();
        assert_eq!(lines[0]["result"], json!({}));
        assert_eq!(lines[1]["error"]["code"], -32700);
    }
}
