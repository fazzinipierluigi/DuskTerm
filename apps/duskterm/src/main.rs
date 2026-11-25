//! `DuskTerm` binary.

#[hotpath::main]
fn main() -> anyhow::Result<()> {
    // `duskterm mcp`: the stdio bridge MCP clients start, to reach the running app.
    #[cfg(all(unix, feature = "mcp-server"))]
    if std::env::args().nth(1).as_deref() == Some("mcp") {
        return dt_mod_mcp_server::bridge_stdio().map_err(anyhow::Error::from);
    }
    duskterm_app::run()
}
