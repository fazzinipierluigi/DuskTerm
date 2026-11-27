//! `DuskTerm` binary.
// A GUI app on Windows: no console window opens next to it. Redirected stdout and stderr
// (benchmark kit, `duskterm mcp` pipes) still work; debug builds keep the console for logs.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[hotpath::main]
fn main() -> anyhow::Result<()> {
    // `duskterm mcp`: the stdio bridge MCP clients start, to reach the running app.
    #[cfg(all(unix, feature = "mcp-server"))]
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        return dt_mod_mcp_server::bridge_stdio().map_err(anyhow::Error::from);
    }
    // `duskterm harness-event`: what a harness's hook runs, to pass its payload to the app
    // (the socket on Unix, a named pipe on Windows).
    #[cfg(all(any(unix, windows), feature = "mcp-server", feature = "harness"))]
    if std::env::args().nth(1).as_deref() == Some("harness-event") {
        return harness_event(std::env::args().skip(2));
    }
    // `duskterm bench-pty <file>`: PTY output throughput with no window (benchmark kit).
    #[cfg(feature = "bench-telemetry")]
    if std::env::args().nth(1).as_deref() == Some("bench-pty") {
        return duskterm_app::bench_pty::run(std::env::args().skip(2));
    }
    duskterm_app::run()
}

/// `duskterm harness-event --harness <id> [--pane <id>] [<payload>]`: the payload is the last
/// argument (Codex `notify`) or stdin (the other harnesses' hooks). The pane defaults to
/// `$DUSKTERM_PANE`, which `DuskTerm` exports to its panes' processes. Prints nothing on
/// stdout, so a status line command shows nothing of its own.
#[cfg(all(any(unix, windows), feature = "mcp-server", feature = "harness"))]
fn harness_event(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    use std::io::Read as _;
    let (mut harness, mut pane, mut payload) = (None, std::env::var("DUSKTERM_PANE").ok(), None);
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--harness" => harness = args.next(),
            "--pane" => pane = args.next(),
            _ if payload.is_none() && !arg.starts_with("--") => payload = Some(arg),
            _ => anyhow::bail!(
                "usage: duskterm harness-event --harness <id> [--pane <id>] [<payload>]"
            ),
        }
    }
    let harness = harness
        .filter(|id| dt_mod_harness::Harness::from_id(id).is_some())
        .ok_or_else(|| {
            anyhow::anyhow!(
                "--harness must be one of: {}",
                dt_mod_harness::ALL
                    .map(dt_mod_harness::Harness::id)
                    .join(", ")
            )
        })?;
    let payload = if let Some(payload) = payload {
        payload
    } else {
        let mut text = String::new();
        let limit = u64::try_from(dt_mod_mcp_server::MAX_EVENT_PAYLOAD + 1).unwrap_or(u64::MAX);
        std::io::stdin()
            .lock()
            .take(limit)
            .read_to_string(&mut text)?;
        text
    };
    dt_mod_mcp_server::send_harness_event(&harness, pane.as_deref(), &payload)?;
    Ok(())
}
