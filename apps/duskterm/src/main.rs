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
    duskterm_app::run()
}
