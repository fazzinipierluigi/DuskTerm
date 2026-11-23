//! Benchmark report and the environment recorded with every result.

use super::stats::Summary;
use serde::Serialize;
use std::fs;
use std::process::Command;

/// Machine and software context of a benchmark run.
#[derive(Clone, Debug, Serialize)]
pub struct Environment {
    pub commit: String,
    pub cpu: String,
    pub kernel: String,
    pub gpu_driver: String,
    pub session: String,
    pub compositor: String,
    pub refresh_hz: String,
    pub scale: String,
}

/// Result of a complete benchmark.
#[derive(Clone, Debug, Serialize)]
pub struct Report {
    pub target: String,
    pub command: String,
    pub evidence: &'static str,
    pub startup_ms: Summary,
    pub rss_kib: Summary,
    pub rss_anon_kib: Summary,
    pub rss_file_kib: Summary,
    pub pss_kib: Summary,
    pub gpu_kib: Summary,
    pub environment: Environment,
}

/// Removes the home directory and user name from a recorded command.
#[must_use]
pub fn redact_command(command: &str, home: Option<&str>, user: Option<&str>) -> String {
    let mut redacted = command.to_owned();
    if let Some(home) = home.filter(|home| !home.is_empty()) {
        redacted = redacted.replace(home, "~");
    }
    if let Some(user) = user.filter(|user| !user.is_empty()) {
        redacted = redacted.replace(user, "<user>");
    }
    redacted
}

fn env_or_unknown(key: &str) -> String {
    std::env::var(key).unwrap_or_else(|_| "unknown".into())
}

fn gpu_driver() -> String {
    fs::read_link("/sys/class/drm/card0/device/driver")
        .or_else(|_| fs::read_link("/sys/class/drm/card1/device/driver"))
        .ok()
        .and_then(|path| path.file_name().map(|n| n.to_string_lossy().into_owned()))
        .unwrap_or_else(|| "unknown".into())
}

/// Captures the current environment. Display values come from
/// `DT_DISPLAY_REFRESH_HZ` and `DT_DISPLAY_SCALE`.
#[must_use]
pub fn capture_environment() -> Environment {
    let commit = Command::new("git")
        .args(["rev-parse", "HEAD"])
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map_or_else(
            || "unknown".into(),
            |output| String::from_utf8_lossy(&output.stdout).trim().to_owned(),
        );
    let cpu = fs::read_to_string("/proc/cpuinfo")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with("model name"))
                .and_then(|line| line.split(':').nth(1))
                .map(|name| name.trim().to_owned())
        })
        .unwrap_or_else(|| "unknown".into());
    let kernel = fs::read_to_string("/proc/sys/kernel/osrelease")
        .map_or_else(|_| "unknown".into(), |text| text.trim().to_owned());
    Environment {
        commit,
        cpu,
        kernel,
        gpu_driver: gpu_driver(),
        session: env_or_unknown("XDG_SESSION_TYPE"),
        compositor: env_or_unknown("XDG_CURRENT_DESKTOP"),
        refresh_hz: env_or_unknown("DT_DISPLAY_REFRESH_HZ"),
        scale: env_or_unknown("DT_DISPLAY_SCALE"),
    }
}
