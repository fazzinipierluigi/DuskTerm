//! What the bar can show: one [`Metric`] per value, its unit and format, and the sources a set
//! of metrics needs, so only those are read.

use crate::Stats;

/// One value the bar can show.
#[derive(Clone, Copy, Debug, Eq, PartialEq, Hash)]
pub enum Metric {
    /// Busy time of every core together, in percent.
    Cpu,
    /// The busiest core, in percent; the bar can draw every core.
    CpuPerCore,
    Load1,
    Load5,
    Load15,
    /// Memory in use, in percent: total minus available.
    Ram,
    /// Swap in use, in percent. Windows: the page file, from the commit charge.
    Swap,
    /// Root filesystem or Windows system drive in use, in percent.
    Disk,
    /// Bytes read per second, every whole disk.
    DiskRead,
    /// Bytes written per second, every whole disk.
    DiskWrite,
    /// Both directions of the network, shown as `↓ rx ↑ tx`; the value is their sum.
    Net,
    NetRx,
    NetTx,
    /// Seconds since boot.
    Uptime,
    /// Processes on the machine.
    Processes,
    /// The CPU package sensor, else the hottest thermal zone, in °C.
    Temperature,
    /// Battery charge, in percent, the mean of every battery.
    Battery,
    /// Tokens of the focused pane's AI harness session, input plus output, from its hooks.
    HarnessTokens,
    /// Estimated cost of that session in US dollars, as the harness reports it.
    HarnessCost,
    /// Time since that session started.
    HarnessSessionTime,
    /// CPU of the focused pane's process tree, in percent of one core.
    ProcessCpu,
    /// Resident memory of the focused pane's process tree.
    ProcessRam,
    /// Network of the focused pane's process tree: no unprivileged source on Linux or
    /// Windows, so always "not available".
    ProcessNet,
}

/// How a metric's value reads.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Unit {
    Percent,
    BytesPerSec,
    Load,
    Seconds,
    Count,
    Celsius,
    /// Bytes, in decimal units.
    Bytes,
    /// A token count: `950`, `16.7k`, `2.3M`.
    Tokens,
    /// US dollars.
    Usd,
}

impl Metric {
    pub const ALL: [Self; 23] = [
        Self::Cpu,
        Self::CpuPerCore,
        Self::Load1,
        Self::Load5,
        Self::Load15,
        Self::Ram,
        Self::Swap,
        Self::Disk,
        Self::DiskRead,
        Self::DiskWrite,
        Self::Net,
        Self::NetRx,
        Self::NetTx,
        Self::Uptime,
        Self::Processes,
        Self::Temperature,
        Self::Battery,
        Self::HarnessTokens,
        Self::HarnessCost,
        Self::HarnessSessionTime,
        Self::ProcessCpu,
        Self::ProcessRam,
        Self::ProcessNet,
    ];

    /// The name in the config file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::CpuPerCore => "cpu_cores",
            Self::Load1 => "load1",
            Self::Load5 => "load5",
            Self::Load15 => "load15",
            Self::Ram => "ram",
            Self::Swap => "swap",
            Self::Disk => "disk",
            Self::DiskRead => "disk_read",
            Self::DiskWrite => "disk_write",
            Self::Net => "net",
            Self::NetRx => "net_rx",
            Self::NetTx => "net_tx",
            Self::Uptime => "uptime",
            Self::Processes => "processes",
            Self::Temperature => "temperature",
            Self::Battery => "battery",
            Self::HarnessTokens => "harness_tokens",
            Self::HarnessCost => "harness_cost",
            Self::HarnessSessionTime => "harness_session_time",
            Self::ProcessCpu => "process_cpu",
            Self::ProcessRam => "process_ram",
            Self::ProcessNet => "process_net",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|metric| metric.key() == key)
    }

    #[must_use]
    pub const fn unit(self) -> Unit {
        match self {
            Self::Cpu
            | Self::CpuPerCore
            | Self::Ram
            | Self::Swap
            | Self::Disk
            | Self::Battery
            | Self::ProcessCpu => Unit::Percent,
            Self::Load1 | Self::Load5 | Self::Load15 => Unit::Load,
            Self::DiskRead
            | Self::DiskWrite
            | Self::Net
            | Self::NetRx
            | Self::NetTx
            | Self::ProcessNet => Unit::BytesPerSec,
            Self::Uptime | Self::HarnessSessionTime => Unit::Seconds,
            Self::HarnessTokens => Unit::Tokens,
            Self::HarnessCost => Unit::Usd,
            Self::ProcessRam => Unit::Bytes,
            Self::Processes => Unit::Count,
            Self::Temperature => Unit::Celsius,
        }
    }

    /// The value a gauge is full at; `None` scales to the largest recent value.
    #[must_use]
    pub const fn full_scale(self) -> Option<f64> {
        match self {
            // A busy tree goes past one core.
            Self::ProcessCpu => None,
            _ => match self.unit() {
                Unit::Percent | Unit::Celsius => Some(100.0),
                _ => None,
            },
        }
    }

    /// The sources this metric is read from.
    #[must_use]
    pub const fn needs(self) -> Needs {
        Needs(match self {
            Self::Cpu => Needs::CPU,
            Self::CpuPerCore => Needs::CORES,
            Self::Load1 | Self::Load5 | Self::Load15 | Self::Processes => Needs::LOAD,
            Self::Ram | Self::Swap => Needs::MEM,
            Self::Disk => Needs::DISK,
            Self::DiskRead | Self::DiskWrite => Needs::DISK_IO,
            Self::Net | Self::NetRx | Self::NetTx => Needs::NET,
            Self::Uptime => Needs::UPTIME,
            Self::Temperature => Needs::THERMAL,
            Self::Battery => Needs::BATTERY,
            Self::ProcessCpu | Self::ProcessRam | Self::ProcessNet => Needs::PROCESS,
            Self::HarnessTokens | Self::HarnessCost | Self::HarnessSessionTime => Needs::HARNESS,
        })
    }
}

/// A set of sources to read, so a sample costs only what the bar shows.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq, Hash)]
pub struct Needs(u16);

impl Needs {
    const CPU: u16 = 1;
    const CORES: u16 = 1 << 1;
    const MEM: u16 = 1 << 2;
    const NET: u16 = 1 << 3;
    const DISK: u16 = 1 << 4;
    const LOAD: u16 = 1 << 5;
    const UPTIME: u16 = 1 << 6;
    const DISK_IO: u16 = 1 << 7;
    const THERMAL: u16 = 1 << 8;
    const BATTERY: u16 = 1 << 9;
    /// The focused pane's process tree: sampled by the app, never by the remote script.
    const PROCESS: u16 = 1 << 10;
    /// Harness hook data: kept by the app, nothing to sample.
    const HARNESS: u16 = 1 << 11;
    /// The letter each source has in the remote script's wish list, in bit order.
    const LETTERS: [char; 10] = ['c', 'k', 'm', 'n', 'd', 'l', 'u', 'i', 't', 'b'];

    /// CPU, memory, disk and network: what [`crate::local_snapshot`] reads.
    pub const BASE: Self = Self(Self::CPU | Self::MEM | Self::NET | Self::DISK);
    /// Every machine source: what a sample can read.
    pub const ALL: Self = Self((1 << 10) - 1);

    /// Whether the focused pane's process tree is shown.
    #[must_use]
    pub const fn process(self) -> bool {
        self.has(Self::PROCESS)
    }

    /// Whether a harness metric is shown.
    #[must_use]
    pub const fn harness(self) -> bool {
        self.has(Self::HARNESS)
    }

    #[must_use]
    pub fn of(metrics: impl IntoIterator<Item = Metric>) -> Self {
        Self(metrics.into_iter().fold(0, |bits, m| bits | m.needs().0))
    }

    /// Whether every source of `other` is in `self`.
    #[must_use]
    pub const fn contains(self, other: Self) -> bool {
        self.0 & other.0 == other.0
    }

    #[must_use]
    pub const fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub(crate) const fn has(self, bit: u16) -> bool {
        self.0 & bit != 0
    }

    // Only the Linux and Windows local readers ask these; macOS has no local source yet.
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn cpu(self) -> bool {
        self.has(Self::CPU) || self.has(Self::CORES)
    }
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Windows has no cheap source for it")
    )]
    pub(crate) const fn cores(self) -> bool {
        self.has(Self::CORES)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn mem(self) -> bool {
        self.has(Self::MEM)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn net(self) -> bool {
        self.has(Self::NET)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn disk(self) -> bool {
        self.has(Self::DISK)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn load(self) -> bool {
        self.has(Self::LOAD)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn uptime(self) -> bool {
        self.has(Self::UPTIME)
    }
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Windows has no cheap source for it")
    )]
    pub(crate) const fn disk_io(self) -> bool {
        self.has(Self::DISK_IO)
    }
    #[cfg_attr(
        not(target_os = "linux"),
        allow(dead_code, reason = "Windows has no cheap source for it")
    )]
    pub(crate) const fn thermal(self) -> bool {
        self.has(Self::THERMAL)
    }
    #[cfg(any(target_os = "linux", windows))]
    pub(crate) const fn battery(self) -> bool {
        self.has(Self::BATTERY)
    }

    /// The remote script's wish list: one lowercase letter per source.
    #[must_use]
    pub fn letters(self) -> String {
        Self::LETTERS
            .iter()
            .enumerate()
            .filter(|(bit, _)| self.0 & (1 << bit) != 0)
            .map(|(_, letter)| *letter)
            .collect()
    }
}

/// The value of `metric` in `stats`, `None` when the machine has no such value or it was not
/// read (no sensor, no battery, no swap, no disk counters, not on this platform).
#[must_use]
pub fn value(stats: &Stats, metric: Metric) -> Option<f64> {
    #[expect(clippy::cast_precision_loss, reason = "shown values fit f64")]
    let bytes = |rate: u64| rate as f64;
    match metric {
        Metric::Cpu => Some(f64::from(stats.cpu_percent)),
        // Over every core, also those past the ones the bar draws.
        Metric::CpuPerCore => {
            (!stats.cores.percents().is_empty()).then(|| f64::from(stats.cores.max()))
        }
        Metric::Load1 => stats.load.map(|l| f64::from(l[0])),
        Metric::Load5 => stats.load.map(|l| f64::from(l[1])),
        Metric::Load15 => stats.load.map(|l| f64::from(l[2])),
        Metric::Ram => Some(f64::from(stats.mem_used_percent)),
        Metric::Swap => stats.swap_used_percent.map(f64::from),
        Metric::Disk => Some(f64::from(stats.disk_used_percent)),
        Metric::DiskRead => stats.disk_read_per_s.map(bytes),
        Metric::DiskWrite => stats.disk_write_per_s.map(bytes),
        Metric::Net => Some(bytes(stats.rx_per_s.saturating_add(stats.tx_per_s))),
        Metric::NetRx => Some(bytes(stats.rx_per_s)),
        Metric::NetTx => Some(bytes(stats.tx_per_s)),
        Metric::Uptime => stats.uptime_s.map(bytes),
        Metric::Processes => stats.processes.map(f64::from),
        Metric::Temperature => stats.temperature_c.map(f64::from),
        Metric::Battery => stats.battery_percent.map(f64::from),
        Metric::HarnessTokens => stats.harness_tokens.map(bytes),
        Metric::HarnessCost => stats.harness_cost_usd.map(f64::from),
        Metric::HarnessSessionTime => stats.harness_session_s.map(f64::from),
        Metric::ProcessCpu => stats.process_cpu_percent.map(f64::from),
        Metric::ProcessRam => stats.process_ram_bytes.map(bytes),
        Metric::ProcessNet => None,
    }
}

/// `value` as the bar prints it: `12%`, `1.2 MB/s`, `0.52`, `3d 4h`, `523`, `48°C`, `254 MB`,
/// `16.7k`, `$0.01`.
#[must_use]
pub fn format_value(metric: Metric, value: f64) -> String {
    match metric.unit() {
        Unit::Percent => format!("{value:.0}%"),
        Unit::BytesPerSec => format_rate(to_u64(value)),
        Unit::Load => format!("{value:.2}"),
        Unit::Count => format!("{value:.0}"),
        Unit::Celsius => format!("{value:.0}°C"),
        Unit::Bytes => format_rate(to_u64(value))
            .strip_suffix("/s")
            .unwrap_or_default()
            .to_owned(),
        Unit::Tokens => {
            if value < 1000.0 {
                format!("{value:.0}")
            } else if value < 1_000_000.0 {
                format!("{:.1}k", value / 1000.0)
            } else {
                format!("{:.1}M", value / 1_000_000.0)
            }
        }
        Unit::Usd => format!("${value:.2}"),
        Unit::Seconds => {
            let s = to_u64(value);
            let (d, h, m) = (s / 86_400, s / 3_600 % 24, s / 60 % 60);
            if d > 0 {
                format!("{d}d {h}h")
            } else if h > 0 {
                format!("{h}h {m}m")
            } else {
                format!("{m}m")
            }
        }
    }
}

fn to_u64(value: f64) -> u64 {
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "`as` saturates; NaN gives 0"
    )]
    let v = value.round() as u64;
    v
}

/// A byte rate in decimal units: one decimal below 10, none above.
#[must_use]
pub fn format_rate(bytes_per_s: u64) -> String {
    const UNITS: [&str; 4] = ["kB/s", "MB/s", "GB/s", "TB/s"];
    if bytes_per_s < 1000 {
        return format!("{bytes_per_s} B/s");
    }
    #[expect(clippy::cast_precision_loss, reason = "a rate shown with one decimal")]
    let mut value = bytes_per_s as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}
