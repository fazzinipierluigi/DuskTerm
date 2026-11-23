//! Behavior of the benchmark harness: statistics, probe parsing, failed runs.
#![cfg(target_os = "linux")]
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::time::Duration;
use xtask::bench::probe::{ProbeError, input_latencies_ns, parse_probe};
use xtask::bench::proc::{parse_drm_fdinfo, parse_private_kib};
use xtask::bench::report::redact_command;
use xtask::bench::stats::summarize;
use xtask::bench::{BenchConfig, run_bench};

const READY: &str = "{\"event\":\"ready\",\"t_ns\":100}\n";

fn temp_dir(name: &str) -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("dt-bench-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn summary_percentiles() {
    let samples: Vec<f64> = (1..=100).rev().map(f64::from).collect();
    let summary = summarize(&samples);
    assert_eq!(summary.n, 100);
    assert!((summary.median - 50.5).abs() < f64::EPSILON);
    assert!((summary.p95 - 95.0).abs() < f64::EPSILON);
    assert!((summary.min - 1.0).abs() < f64::EPSILON);
    assert!((summary.max - 100.0).abs() < f64::EPSILON);
}

#[test]
fn latency_pairs_input_to_next_frame() {
    let text = format!(
        "{READY}{}{}{}{}{}",
        "{\"event\":\"frame\",\"t_ns\":150}\n",
        "{\"event\":\"input\",\"t_ns\":200,\"id\":1}\n",
        "{\"event\":\"frame\",\"t_ns\":260}\n",
        "{\"event\":\"input\",\"t_ns\":300,\"id\":2}\n",
        "{\"event\":\"frame\",\"t_ns\":390}\n",
    );
    let run = parse_probe(&text).unwrap();
    assert_eq!(input_latencies_ns(&run), vec![60, 90]);
}

#[test]
fn missing_ready_is_error() {
    let text = "{\"event\":\"frame\",\"t_ns\":150}\n";
    assert!(matches!(parse_probe(text), Err(ProbeError::MissingReady)));
}

#[test]
fn truncated_probe_is_error() {
    let text = format!("{READY}{{\"event\":\"fra");
    assert!(matches!(
        parse_probe(&text),
        Err(ProbeError::Malformed { line: 2, .. })
    ));
}

#[test]
fn crashed_target_records_no_result() {
    let dir = temp_dir("crash");
    let out = dir.join("result.json");
    let config = BenchConfig {
        target: "crash".into(),
        command: "exit 3".into(),
        runs: 1,
        out: out.clone(),
        ready_timeout: Duration::from_secs(2),
        settle: Duration::from_millis(10),
    };
    let error = run_bench(&config).unwrap_err().to_string();
    assert!(error.contains("exited before ready"), "{error}");
    assert!(!out.exists());
}

#[test]
fn successful_target_writes_all_runs() {
    let dir = temp_dir("ok");
    let out = dir.join("result.json");
    let command = format!(
        "printf '%s' '{}' > \"$DT_PROBE_FILE\"; exec sleep 5",
        READY.trim_end().to_owned() + "\n"
    );
    let config = BenchConfig {
        target: "ok".into(),
        command,
        runs: 2,
        out: out.clone(),
        ready_timeout: Duration::from_secs(2),
        settle: Duration::from_millis(20),
    };
    let report = run_bench(&config).unwrap();
    assert_eq!(report.startup_ms.n, 2);
    assert!(report.rss_kib.min > 0.0);
    assert!(report.rss_anon_kib.min > 0.0);
    assert!(report.rss_anon_kib.max <= report.rss_kib.max);
    let saved: serde_json::Value =
        serde_json::from_str(&std::fs::read_to_string(out).unwrap()).unwrap();
    assert_eq!(saved["target"], "ok");
    assert!(saved["environment"]["kernel"].is_string());
}

#[test]
fn drm_fdinfo_reports_client_and_resident_kib() {
    let text = "drm-driver:\ti915\ndrm-client-id:\t42\ndrm-total-system0:\t35 MiB\ndrm-resident-system0:\t12 MiB\ndrm-resident-stolen-local0:\t512 KiB\n";
    assert_eq!(parse_drm_fdinfo(text), Some((42, 12 * 1024 + 512)));
}

#[test]
fn non_drm_fdinfo_is_ignored() {
    assert_eq!(parse_drm_fdinfo("pos:\t0\nflags:\t02\n"), None);
}

#[test]
fn recorded_command_contains_no_user_paths() {
    let command =
        "exec /home/alice/work/dusk/app --dir=/tmp/scratch-home-alice/x --cfg=/home/alice/.cfg";
    let replacements = [
        ("/home/alice/work/dusk", "<repo>"),
        ("/tmp/scratch-home-alice", "<tmp>"),
        ("/home/alice", "~"),
        ("alice", "<user>"),
    ];
    assert_eq!(
        redact_command(command, &replacements),
        "exec <repo>/app --dir=<tmp>/x --cfg=~/.cfg"
    );
}

#[test]
fn frame_before_ready_keeps_waiting() {
    let dir = temp_dir("early-frame");
    let out = dir.join("result.json");
    let command = concat!(
        "printf '%s\\n' '{\"event\":\"frame\",\"t_ns\":1}' > \"$DT_PROBE_FILE\"; sleep 0.1; ",
        "printf '%s\\n' '{\"event\":\"ready\",\"t_ns\":2}' >> \"$DT_PROBE_FILE\"; exec sleep 5"
    );
    let config = BenchConfig {
        target: "early-frame".into(),
        command: command.into(),
        runs: 1,
        out,
        ready_timeout: Duration::from_secs(2),
        settle: Duration::from_millis(10),
    };
    let report = run_bench(&config).unwrap();
    assert!(report.startup_ms.min >= 90.0);
}

fn config(name: &str, command: &str, runs: usize) -> (BenchConfig, std::path::PathBuf) {
    let out = temp_dir(name).join("result.json");
    let config = BenchConfig {
        target: name.into(),
        command: command.into(),
        runs,
        out: out.clone(),
        ready_timeout: Duration::from_secs(2),
        settle: Duration::from_millis(80),
    };
    (config, out)
}

#[test]
fn zero_runs_is_rejected() {
    let (config, out) = config("zero-runs", "exit 3", 0);
    assert!(run_bench(&config).is_err());
    assert!(!out.exists());
}

#[test]
fn malformed_probe_after_ready_invalidates_result() {
    let command = concat!(
        "printf '%s\\n' '{\"event\":\"ready\",\"t_ns\":1}' > \"$DT_PROBE_FILE\"; sleep 0.02; ",
        "printf '%s\\n' '{\"event\":\"fra' >> \"$DT_PROBE_FILE\"; exec sleep 5"
    );
    let (config, out) = config("late-malformed", command, 1);
    assert!(run_bench(&config).is_err());
    assert!(!out.exists());
}

#[test]
fn dead_app_behind_wrapper_records_no_result() {
    let command = concat!(
        "sleep 0.01 & app=$!; ",
        "printf '{\"event\":\"ready\",\"t_ns\":1,\"pid\":%s}\\n' \"$app\" > \"$DT_PROBE_FILE\"; ",
        "wait $app; sleep 5"
    );
    let (config, out) = config("dead-app", command, 1);
    let error = run_bench(&config).unwrap_err().to_string();
    assert!(error.contains("not alive"), "{error}");
    assert!(!out.exists());
}

#[test]
fn private_memory_sums_clean_and_dirty() {
    let text = "Rss: 100 kB\nPss: 80 kB\nPrivate_Clean: 10 kB\nPrivate_Dirty: 32 kB\nShared_Clean: 58 kB\n";
    assert_eq!(parse_private_kib(text), 42);
}
