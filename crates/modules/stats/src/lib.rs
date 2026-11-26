//! System stats sampling: CPU, memory, root disk and network counters of the local machine
//! or of a Linux server over SSH.
//!
//! The crate has no global state, starts no thread and allocates nothing until a snapshot is
//! asked for. Rates need two snapshots: the caller keeps the previous one and calls [`rates`].
//!
//! Network counters on Linux sum every interface but `lo`, so container and virtual interfaces
//! (`docker0`, `veth*`, bridges) are counted too, and their traffic may count twice. On Windows
//! only hardware interfaces that are not filter entries are counted.

use std::time::Instant;

mod local;
mod proc;
mod remote;

pub use local::local_snapshot;
pub use proc::parse_proc;
pub use remote::{REMOTE_SCRIPT, RemoteReader};

/// Raw counters of one machine at one instant.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Snapshot {
    /// CPU time spent busy, in the platform's tick unit.
    pub cpu_busy: u64,
    /// All CPU time, busy plus idle, in the same unit as `cpu_busy`.
    pub cpu_total: u64,
    pub mem_total_kib: u64,
    pub mem_available_kib: u64,
    /// Root filesystem (`/`) or the Windows system drive.
    pub disk_total_kib: u64,
    /// Space available to an unprivileged user.
    pub disk_free_kib: u64,
    /// Bytes received over every interface but the loopback.
    pub net_rx: u64,
    /// Bytes sent over every interface but the loopback.
    pub net_tx: u64,
    pub at: Instant,
}

/// Values shown to the user, from two snapshots.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Stats {
    pub cpu_percent: f32,
    pub mem_used_percent: f32,
    pub disk_used_percent: f32,
    pub rx_per_s: u64,
    pub tx_per_s: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum StatsError {
    /// The remote machine is not Linux, so it has no `/proc` to read.
    #[error("not available: the remote system is not Linux")]
    NotLinux,
    #[error("malformed {0} data")]
    Parse(&'static str),
    /// A remote sample grew past the reader's limit without its end marker.
    #[error("remote sample too large")]
    TooLarge,
    #[error("system stats are not available on this platform")]
    Unsupported,
    #[error("{what}: {source}")]
    Io {
        what: &'static str,
        source: std::io::Error,
    },
}

/// Rates between two snapshots. A counter that went backwards (wrap or reset) gives 0, not a
/// spike; the same instant twice gives no rate.
#[must_use]
pub fn rates(before: &Snapshot, after: &Snapshot) -> Stats {
    let busy = after.cpu_busy.checked_sub(before.cpu_busy);
    let total = after.cpu_total.checked_sub(before.cpu_total);
    let cpu_percent = match (busy, total) {
        (Some(busy), Some(total)) if total > 0 && busy <= total => percent(busy, total),
        _ => 0.0,
    };
    let secs = after.at.saturating_duration_since(before.at).as_secs_f64();
    let per_s = |b: u64, a: u64| -> u64 {
        match a.checked_sub(b) {
            Some(delta) if secs > 0.0 => {
                #[expect(clippy::cast_precision_loss, reason = "byte rates fit f64")]
                let rate = delta as f64 / secs;
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "rate is finite and non-negative; `as` saturates"
                )]
                let rate = rate.round() as u64;
                rate
            }
            _ => 0,
        }
    };
    Stats {
        cpu_percent,
        mem_used_percent: used_percent(after.mem_total_kib, after.mem_available_kib),
        disk_used_percent: used_percent(after.disk_total_kib, after.disk_free_kib),
        rx_per_s: per_s(before.net_rx, after.net_rx),
        tx_per_s: per_s(before.net_tx, after.net_tx),
    }
}

fn used_percent(total: u64, free: u64) -> f32 {
    if total == 0 {
        return 0.0;
    }
    percent(total.saturating_sub(free), total)
}

fn percent(part: u64, whole: u64) -> f32 {
    #[expect(
        clippy::cast_precision_loss,
        reason = "a percentage needs no exact u64"
    )]
    let ratio = part as f64 / whole as f64;
    #[expect(clippy::cast_possible_truncation, reason = "0..=100 fits f32")]
    let pct = (ratio * 100.0) as f32;
    pct
}
