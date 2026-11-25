//! Project automation entry point, invoked as `cargo xtask <command>`.

use anyhow::{Context, bail};
use std::path::PathBuf;
#[cfg(target_os = "linux")]
use std::time::Duration;
#[cfg(target_os = "linux")]
use xtask::bench::{BenchConfig, run_bench};

fn main() -> anyhow::Result<()> {
    let mut args = std::env::args().skip(1);
    match args.next().as_deref() {
        #[cfg(target_os = "linux")]
        Some("bench") => bench(args),
        Some("release-check") => release_check(args),
        Some("ci-gate") => ci_gate(args),
        Some("win-bundle") => win_bundle(args),
        Some("install-desktop") => install_desktop(args),
        Some("plugin-component") => plugin_component(args),
        Some(command) => bail!("unknown xtask command: {command}"),
        None => bail!("usage: cargo xtask <command>"),
    }
}

/// `cargo xtask plugin-component <core.wasm> <plugin.wasm>`: turns a plugin built for
/// `wasm32-unknown-unknown` with `wit-bindgen` into the component `DuskTerm` loads.
fn plugin_component(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let input = PathBuf::from(args.next().context("missing the core .wasm path")?);
    let output = PathBuf::from(args.next().context("missing the output path")?);
    let core = std::fs::read(&input).with_context(|| format!("reading {}", input.display()))?;
    let component = wit_component::ComponentEncoder::default()
        .module(&core)?
        .validate(true)
        .encode()?;
    std::fs::write(&output, &component).with_context(|| format!("writing {}", output.display()))?;
    println!("{} ({} bytes)", output.display(), component.len());
    Ok(())
}

/// `cargo xtask install-desktop [--binary PATH]`: the desktop entry and icons for this user.
fn install_desktop(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let repo = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .context("xtask has no parent directory")?
        .to_path_buf();
    let mut binary = repo.join("target/release/duskterm");
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--binary" => binary = PathBuf::from(args.next().context("--binary needs a value")?),
            other => bail!("unknown flag: {other}"),
        }
    }
    let data_home = std::env::var_os("XDG_DATA_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".local/share")))
        .context("neither XDG_DATA_HOME nor HOME is set")?;
    for file in xtask::desktop::install(&repo, &data_home, &binary)? {
        println!("{}", file.display());
    }
    Ok(())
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

fn ci_gate(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let mut file = None;
    while let Some(flag) = args.next() {
        match flag.as_str() {
            "--file" => file = Some(PathBuf::from(args.next().context("--file needs a value")?)),
            _ => bail!("unknown ci-gate flag: {flag}"),
        }
    }
    let file = file.context("--file is required")?;
    let runs: Vec<xtask::release_check::CheckRun> = serde_json::from_slice(&std::fs::read(file)?)?;
    xtask::release_check::ci_green(&runs)?;
    println!("all required CI jobs are green");
    Ok(())
}

fn release_check(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut tag, mut sha, mut main_ref) = (None, None, "origin/main".to_owned());
    while let Some(flag) = args.next() {
        let value = args
            .next()
            .with_context(|| format!("{flag} needs a value"))?;
        match flag.as_str() {
            "--tag" => tag = Some(value),
            "--sha" => sha = Some(value),
            "--main-ref" => main_ref = value,
            _ => bail!("unknown release-check flag: {flag}"),
        }
    }
    let tag = tag.context("--tag is required")?;
    let sha = sha.context("--sha is required")?;
    xtask::release_check::check_release(&std::env::current_dir()?, &tag, &sha, &main_ref)?;
    println!("release {tag} at {sha} is valid");
    Ok(())
}

#[cfg(target_os = "linux")]
fn bench(mut args: impl Iterator<Item = String>) -> anyhow::Result<()> {
    let (mut target, mut command, mut out) = (None, None, None);
    let (mut runs, mut settle_ms, mut timeout_ms) = (10_usize, 2_000_u64, 30_000_u64);
    let mut allow_few_runs = false;
    while let Some(flag) = args.next() {
        if flag == "--allow-few-runs" {
            allow_few_runs = true;
            continue;
        }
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
    if runs < 10 && !allow_few_runs {
        bail!("--runs must be at least 10, or pass --allow-few-runs for a non-reportable run");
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
