//! Project automation entry point, invoked as `cargo xtask <command>`.

use anyhow::{Context, bail};
use std::path::PathBuf;
use std::time::Duration;
use xtask::bench::{BenchConfig, run_bench};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        Some("bench") => bench(args),
        Some("win-bundle") => win_bundle(args),
        Some(command) => bail!("unknown xtask command: {command}"),
        None => bail!("usage: cargo xtask <command>"),
    }
}

fn win_bundle(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let mut out = PathBuf::from("dist/duskterm-phase0-windows.zip");
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--out" => out = PathBuf::from(args.next().context("--out needs a value")?),
            _ => bail!("unknown win-bundle flag: {flag}"),
        }
    }
    let names = xtask::bundle::build_bundle(&std::env::current_dir()?, &out)?;
    println!("{}: {} files", out.display(), names.len());
    Ok(())
}

fn bench(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut target, mut command, mut out) = (None, None, None);
    let (mut runs, mut settle_ms, mut timeout_ms) = (10_usize, 2_000_u64, 30_000_u64);
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--target" => target = Some(value),
            "--cmd" => command = Some(value),
            "--out" => out = Some(PathBuf::from(value)),
            "--runs" => runs = value.parse().context("invalid --runs")?,
            "--settle-ms" => settle_ms = value.parse().context("invalid --settle-ms")?,
            "--ready-timeout-ms" => {
                timeout_ms = value.parse().context("invalid --ready-timeout-ms")?;
            }
            _ => bail!("unknown bench flag: {flag}"),
        }
    }
    let config = BenchConfig {
        target: target.context("--target is required")?,
        command: command.context("--cmd is required")?,
        runs,
        out: out.context("--out is required")?,
        ready_timeout: Duration::from_millis(timeout_ms),
        settle: Duration::from_millis(settle_ms),
    };
    let report = run_bench(&config)?;
    println!("{}", serde_json::to_string_pretty(&report)?);
    Ok(())
}
