//! System stats sampling: CPU (total and per core), load, memory, swap, root disk, disk IO,
//! network, uptime, processes, temperature and battery of the local machine or of a Linux
//! server over SSH, and CPU and memory of a pane's process tree. A sample reads only the sources its [`Needs`] name.
//!
//! The crate has no global state, starts no thread and allocates nothing until a snapshot is
//! asked for. Rates need two snapshots: the caller keeps the previous one and calls [`rates`].
//!
//! Network counters on Linux sum every interface but `lo`, so container and virtual interfaces
//! (`docker0`, `veth*`, bridges) are counted too, and their traffic may count twice. On Windows
//! only hardware interfaces that are not filter entries are counted.

use std::time::Instant;

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

mod local;
mod metric;
mod proc;
mod process;
mod remote;

pub use local::{local_sample, local_snapshot};
pub use metric::{Metric, Needs, Unit, format_rate, format_value, value};
pub use proc::{Sources, parse_proc, parse_sources};
pub use process::{
    ProcStat, ProcessSample, parse_pid_stat, parse_vm_rss_kib, process_cpu_percent, process_sample,
    tree_sample,
};
pub use remote::{REMOTE_SCRIPT, RemoteReader, remote_command, remote_command_with};

pub const ID: &str = "stats";
/// Shows or hides the bar; the app handles it.
pub const TOGGLE: &str = "stats.toggle";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "System stats",
    description: "CPU, memory, disk and network of the machine the focused tab runs on",
    depends_on: &[],
    activation: &[Activation::OnCommand(TOGGLE)],
    commands: &[CommandDecl {
        id: TOGGLE,
        title: "System stats: Show or hide the bar",
    }],
    default_enabled: false,
    estimated_kib: 16,
};

pub static MODULE: StatsModule = StatsModule;

/// The module: the app draws the bar and samples while it is on and shown.
pub struct StatsModule;

struct Active;

impl Module for StatsModule {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// Raw counters of one machine at one instant. A source that was not read, or that the machine
/// lacks, is 0 or `None`.
#[derive(Debug, Clone, PartialEq)]
pub struct Snapshot {
    /// CPU time spent busy, in the platform's tick unit.
    pub cpu_busy: u64,
    /// All CPU time, busy plus idle, in the same unit as `cpu_busy`.
    pub cpu_total: u64,
    pub mem_total_kib: u64,
    pub mem_available_kib: u64,
    /// Root filesystem (`/`) or the Windows system drive, sized as `df` sizes it for its
    /// percentage: used plus available to an unprivileged user, so root's reserve is left out.
    pub disk_total_kib: u64,
    /// Space available to an unprivileged user.
    pub disk_free_kib: u64,
    /// Bytes received over every interface but the loopback.
    pub net_rx: u64,
    /// Bytes sent over every interface but the loopback.
    pub net_tx: u64,
    /// Whether the network counters could be read. When not, they are 0 and the rates from this
    /// snapshot are 0, while the other fields still count.
    pub net_ok: bool,
    /// Busy and total time of each core, `cpu0` first; empty when not read.
    pub cores: Vec<(u64, u64)>,
    /// Swap total and free KiB; `None` when not read.
    pub swap: Option<(u64, u64)>,
    /// Load averages over 1, 5 and 15 minutes.
    pub load: Option<[f32; 3]>,
    pub processes: Option<u32>,
    pub uptime_s: Option<u64>,
    /// Bytes read and written since boot, every whole disk.
    pub disk_io: Option<(u64, u64)>,
    pub temperature_c: Option<f32>,
    pub battery_percent: Option<f32>,
    /// The focused pane's process tree, when the bar shows a process metric; the app fills it.
    pub process: Option<ProcessSample>,
    pub at: Instant,
}

impl Snapshot {
    /// A snapshot with nothing read.
    #[must_use]
    pub const fn empty(at: Instant) -> Self {
        Self {
            cpu_busy: 0,
            cpu_total: 0,
            mem_total_kib: 0,
            mem_available_kib: 0,
            disk_total_kib: 0,
            disk_free_kib: 0,
            net_rx: 0,
            net_tx: 0,
            net_ok: false,
            cores: Vec::new(),
            swap: None,
            load: None,
            processes: None,
            uptime_s: None,
            disk_io: None,
            temperature_c: None,
            battery_percent: None,
            process: None,
            at,
        }
    }
}

/// Cores the bar draws one by one; a machine with more shows the first ones, and its busiest
/// core still counts.
pub const MAX_CORES: usize = 64;

/// Per-core busy percentages, kept inline so [`Stats`] stays `Copy`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Cores {
    len: u8,
    max: u8,
    percent: [u8; MAX_CORES],
}

impl Default for Cores {
    fn default() -> Self {
        Self {
            len: 0,
            max: 0,
            percent: [0; MAX_CORES],
        }
    }
}

impl Cores {
    /// The percentages of the first [`MAX_CORES`] cores.
    #[must_use]
    pub fn percents(&self) -> &[u8] {
        &self.percent[..usize::from(self.len)]
    }

    /// The busiest core, of all of them.
    #[must_use]
    pub const fn max(&self) -> u8 {
        self.max
    }

    fn push(&mut self, pct: u8) {
        self.max = self.max.max(pct);
        if usize::from(self.len) < MAX_CORES {
            self.percent[usize::from(self.len)] = pct;
            self.len += 1;
        }
    }
}

/// Values shown to the user, from two snapshots. `None` is "not available".
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Stats {
    pub cpu_percent: f32,
    pub mem_used_percent: f32,
    pub disk_used_percent: f32,
    pub rx_per_s: u64,
    pub tx_per_s: u64,
    pub cores: Cores,
    pub swap_used_percent: Option<f32>,
    pub load: Option<[f32; 3]>,
    pub processes: Option<u32>,
    pub uptime_s: Option<u64>,
    pub disk_read_per_s: Option<u64>,
    pub disk_write_per_s: Option<u64>,
    pub temperature_c: Option<f32>,
    pub battery_percent: Option<f32>,
    /// CPU of the focused pane's process tree, in percent of one core.
    pub process_cpu_percent: Option<f32>,
    /// Resident memory of the focused pane's process tree.
    pub process_ram_bytes: Option<u64>,
    /// The focused pane's AI harness session, from its hook events; the app fills them.
    pub harness_tokens: Option<u64>,
    pub harness_cost_usd: Option<f32>,
    pub harness_session_s: Option<u32>,
}

#[derive(Debug, thiserror::Error)]
pub enum StatsError {
    /// The remote machine is not Linux, so it has no `/proc` to read.
    #[error("not available: the remote system is not Linux")]
    NotLinux,
    /// The remote stream ended, or never printed the script's first line (exec refused, a login
    /// shell that cannot run it).
    #[error("not available: the remote did not answer")]
    Unavailable,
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
/// spike; the same instant twice gives no rate. Busy time is capped at the total, because
/// Linux's iowait can go backwards and make busy grow faster than total.
#[must_use]
pub fn rates(before: &Snapshot, after: &Snapshot) -> Stats {
    let cpu_percent = busy_percent(
        (before.cpu_busy, before.cpu_total),
        (after.cpu_busy, after.cpu_total),
    );
    let mut cores = Cores::default();
    for (b, a) in before.cores.iter().zip(&after.cores) {
        #[expect(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            reason = "0..=100"
        )]
        cores.push(busy_percent(*b, *a).round().clamp(0.0, 100.0) as u8);
    }
    let net_ok = before.net_ok && after.net_ok;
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
    let io = before.disk_io.zip(after.disk_io);
    Stats {
        cpu_percent,
        cores,
        swap_used_percent: after
            .swap
            .filter(|(total, _)| *total > 0)
            .map(|(total, free)| used_percent(total, free)),
        load: after.load,
        processes: after.processes,
        uptime_s: after.uptime_s,
        disk_read_per_s: io.map(|((r0, _), (r1, _))| per_s(r0, r1)),
        disk_write_per_s: io.map(|((_, w0), (_, w1))| per_s(w0, w1)),
        temperature_c: after.temperature_c,
        battery_percent: after.battery_percent,
        process_cpu_percent: before
            .process
            .as_ref()
            .zip(after.process.as_ref())
            .and_then(|(b, a)| process_cpu_percent(b, a)),
        process_ram_bytes: after.process.map(|p| p.rss_bytes),
        harness_tokens: None,
        harness_cost_usd: None,
        harness_session_s: None,
        mem_used_percent: used_percent(after.mem_total_kib, after.mem_available_kib),
        disk_used_percent: used_percent(after.disk_total_kib, after.disk_free_kib),
        rx_per_s: if net_ok {
            per_s(before.net_rx, after.net_rx)
        } else {
            0
        },
        tx_per_s: if net_ok {
            per_s(before.net_tx, after.net_tx)
        } else {
            0
        },
    }
}

/// Busy share between two `(busy, total)` readings, busy capped at the total.
fn busy_percent(before: (u64, u64), after: (u64, u64)) -> f32 {
    match (after.0.checked_sub(before.0), after.1.checked_sub(before.1)) {
        (Some(busy), Some(total)) if total > 0 => percent(busy.min(total), total),
        _ => 0.0,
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
