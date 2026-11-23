//! Project automation entry point, invoked as `cargo xtask <command>`.

use anyhow::bail;

fn main() -> anyhow::Result<()> {
    match std::env::args().nth(1) {
        Some(command) => bail!("unknown xtask command: {command}"),
        None => bail!("usage: cargo xtask <command>"),
    }
}
