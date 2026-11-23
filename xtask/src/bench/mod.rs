//! Reproducible startup and memory benchmark for terminal targets.

pub mod probe;
pub mod proc;
pub mod report;
pub mod stats;

use anyhow::{Context, bail};
use probe::{EventKind, ProbeError, parse_probe};
use report::{Report, capture_environment, redact_command};
use stats::summarize;
use std::fs;
use std::os::unix::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

/// Settings of one benchmark.
#[derive(Clone, Debug)]
pub struct BenchConfig {
    pub target: String,
    /// Shell command. It must write a `ready` event to `$DT_PROBE_FILE`.
    pub command: String,
    pub runs: usize,
    pub out: PathBuf,
    pub ready_timeout: Duration,
    pub settle: Duration,
}

struct Sample {
    startup_ms: f64,
    rss_kib: f64,
    rss_anon_kib: f64,
    rss_file_kib: f64,
    pss_kib: f64,
    private_kib: f64,
    gpu_kib: f64,
}

/// Kills the target's process group when dropped, even on early errors.
struct Group(Child);

impl Drop for Group {
    fn drop(&mut self) {
        let group = format!("-{}", self.0.id());
        let _ = Command::new("kill")
            .args(["-KILL", "--", &group])
            .stderr(Stdio::null())
            .status();
        let _ = self.0.wait();
    }
}

fn is_ready(path: &Path) -> anyhow::Result<bool> {
    let Ok(text) = fs::read_to_string(path) else {
        return Ok(false);
    };
    if !text.ends_with('\n') {
        return Ok(false);
    }
    match parse_probe(&text) {
        Ok(_) => Ok(true),
        Err(ProbeError::MissingReady) => Ok(false),
        Err(error) => Err(error.into()),
    }
}

fn run_once(config: &BenchConfig, index: usize) -> anyhow::Result<Sample> {
    let probe = std::env::temp_dir().join(format!(
        "dt-probe-{}-{}-{index}.jsonl",
        std::process::id(),
        config.target
    ));
    let _ = fs::remove_file(&probe);
    let start = Instant::now();
    let child = Command::new("sh")
        .args(["-c", &config.command])
        .env("DT_PROBE_FILE", &probe)
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .process_group(0)
        .spawn()
        .context("failed to spawn target")?;
    let mut group = Group(child);
    let result = sample(config, &mut group, &probe, start);
    drop(group);
    let _ = fs::remove_file(&probe);
    result
}

fn sample(
    config: &BenchConfig,
    group: &mut Group,
    probe: &Path,
    start: Instant,
) -> anyhow::Result<Sample> {
    loop {
        if is_ready(probe)? {
            break;
        }
        if let Some(status) = group.0.try_wait()? {
            bail!("target {} exited before ready: {status}", config.target);
        }
        if start.elapsed() > config.ready_timeout {
            bail!("target {} not ready within timeout", config.target);
        }
        std::thread::sleep(Duration::from_millis(1));
    }
    let startup_ms = start.elapsed().as_secs_f64() * 1_000.0;
    std::thread::sleep(config.settle);
    if let Some(status) = group.0.try_wait()? {
        bail!("target {} exited while settling: {status}", config.target);
    }
    let run = parse_probe(&fs::read_to_string(probe)?)?;
    let root = run
        .events
        .iter()
        .find(|event| event.event == EventKind::Ready)
        .and_then(|event| event.pid)
        .unwrap_or_else(|| group.0.id());
    if !proc::is_alive(root) {
        bail!("target {} app process {root} is not alive", config.target);
    }
    let memory = proc::tree_memory(root);
    if memory.rss_kib == 0 {
        bail!("target {} reported no memory", config.target);
    }
    #[allow(clippy::cast_precision_loss, reason = "KiB values fit in f64")]
    Ok(Sample {
        startup_ms,
        rss_kib: memory.rss_kib as f64,
        rss_anon_kib: memory.rss_anon_kib as f64,
        rss_file_kib: memory.rss_file_kib as f64,
        pss_kib: memory.pss_kib as f64,
        private_kib: memory.private_kib as f64,
        gpu_kib: memory.gpu_kib as f64,
    })
}

fn recorded_command(command: &str) -> String {
    let repo =
        std::env::current_dir().map_or_else(|_| String::new(), |path| path.display().to_string());
    let tmp = std::env::temp_dir().display().to_string();
    let tmp = tmp.trim_end_matches('/').to_owned();
    let home = std::env::var("HOME").unwrap_or_default();
    let user = std::env::var("USER").unwrap_or_default();
    redact_command(
        command,
        &[
            (&repo, "<repo>"),
            (&tmp, "<tmp>"),
            (&home, "~"),
            (&user, "<user>"),
        ],
    )
}

/// Runs the benchmark. The report is written only if every run succeeds.
///
/// # Errors
/// Returns an error if any run fails or the report cannot be written.
pub fn run_bench(config: &BenchConfig) -> anyhow::Result<Report> {
    if config.runs == 0 {
        bail!("benchmark needs at least one run");
    }
    let mut samples = Vec::with_capacity(config.runs);
    for index in 0..config.runs {
        samples.push(run_once(config, index)?);
    }
    let pick = |f: fn(&Sample) -> f64| samples.iter().map(f).collect::<Vec<_>>();
    let report = Report {
        target: config.target.clone(),
        command: recorded_command(&config.command),
        evidence: "measured",
        startup_ms: summarize(&pick(|s| s.startup_ms)),
        rss_kib: summarize(&pick(|s| s.rss_kib)),
        rss_anon_kib: summarize(&pick(|s| s.rss_anon_kib)),
        rss_file_kib: summarize(&pick(|s| s.rss_file_kib)),
        pss_kib: summarize(&pick(|s| s.pss_kib)),
        private_kib: summarize(&pick(|s| s.private_kib)),
        gpu_kib: summarize(&pick(|s| s.gpu_kib)),
        environment: capture_environment(),
    };
    if let Some(parent) = config.out.parent() {
        fs::create_dir_all(parent)?;
    }
    let partial = config.out.with_extension("partial");
    fs::write(&partial, serde_json::to_vec_pretty(&report)?)?;
    fs::rename(&partial, &config.out)?;
    Ok(report)
}
