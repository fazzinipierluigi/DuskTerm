//! Parsing of Linux `/proc` text and `df -kP` output. The text may come from an untrusted
//! remote server: every number is checked and nothing panics.

use std::time::Instant;

use crate::{Snapshot, StatsError};

/// The text of each source, `None` when it was not read. `stat` may hold the `cpu` line alone
/// or every `cpu*` line; `thermal` holds `<zone type> <millidegrees>` lines; `battery` holds one
/// capacity per battery, in percent.
#[derive(Clone, Copy, Debug, Default)]
pub struct Sources<'a> {
    pub stat: Option<&'a str>,
    pub meminfo: Option<&'a str>,
    pub net_dev: Option<&'a str>,
    pub df: Option<&'a str>,
    pub loadavg: Option<&'a str>,
    pub uptime: Option<&'a str>,
    pub diskstats: Option<&'a str>,
    pub thermal: Option<&'a str>,
    pub battery: Option<&'a str>,
}

/// Builds a snapshot from the first line of `/proc/stat`, `/proc/meminfo`, `/proc/net/dev` and
/// the output of `df -kP /`. Network counters exclude `lo`.
///
/// # Errors
/// [`StatsError::Parse`] names the first input that is malformed.
pub fn parse_proc(
    stat: &str,
    meminfo: &str,
    net_dev: &str,
    df: &str,
) -> Result<Snapshot, StatsError> {
    parse_sources(&Sources {
        stat: Some(stat),
        meminfo: Some(meminfo),
        net_dev: Some(net_dev),
        df: Some(df),
        ..Sources::default()
    })
}

/// Builds a snapshot from whatever sources were read. The four first sources (`stat`,
/// `meminfo`, `net_dev`, `df`) must parse when present; the others give `None` when malformed,
/// so a strange sensor or battery never costs the whole sample.
///
/// # Errors
/// [`StatsError::Parse`] names the first of the four first inputs that is malformed.
pub fn parse_sources(sources: &Sources) -> Result<Snapshot, StatsError> {
    let disk = sources.df.map(parse_df).transpose()?;
    build(sources, disk)
}

/// As [`parse_sources`], with the disk's total and free KiB already known (`statvfs`).
pub(crate) fn build(sources: &Sources, disk: Option<(u64, u64)>) -> Result<Snapshot, StatsError> {
    let mut snap = Snapshot::empty(Instant::now());
    if let Some(stat) = sources.stat.filter(|s| !s.trim().is_empty()) {
        (snap.cpu_busy, snap.cpu_total) = parse_stat(stat)?;
        snap.cores = parse_cores(stat);
    }
    if let Some(meminfo) = sources.meminfo {
        (snap.mem_total_kib, snap.mem_available_kib, snap.swap) = parse_meminfo(meminfo)?;
    }
    if let Some(net_dev) = sources.net_dev {
        (snap.net_rx, snap.net_tx) = parse_net_dev(net_dev)?;
        snap.net_ok = true;
    }
    if let Some((total, free)) = disk {
        snap.disk_total_kib = total;
        snap.disk_free_kib = free;
    }
    if let Some(loadavg) = sources.loadavg {
        (snap.load, snap.processes) = parse_loadavg(loadavg);
    }
    snap.uptime_s = sources.uptime.and_then(parse_uptime);
    snap.disk_io = sources.diskstats.and_then(parse_diskstats);
    snap.temperature_c = sources.thermal.and_then(parse_thermal);
    snap.battery_percent = sources.battery.and_then(parse_battery);
    Ok(snap)
}

/// Every `cpuN` line, in order; a malformed line ends the list.
fn parse_cores(stat: &str) -> Vec<(u64, u64)> {
    stat.lines()
        .filter(|l| {
            l.split_whitespace()
                .next()
                .and_then(|name| name.strip_prefix("cpu"))
                .is_some_and(|n| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        })
        .map_while(|l| busy_total(l).ok())
        .collect()
}

/// `/proc/loadavg`: `0.70 1.59 2.46 1/1846 1224442`; the total after the slash counts processes.
fn parse_loadavg(text: &str) -> (Option<[f32; 3]>, Option<u32>) {
    let mut fields = text.split_whitespace();
    let mut load = [0f32; 3];
    let mut ok = true;
    for slot in &mut load {
        match fields.next().and_then(|v| v.parse::<f32>().ok()) {
            Some(v) if v.is_finite() && v >= 0.0 => *slot = v,
            _ => ok = false,
        }
    }
    let processes = fields
        .next()
        .and_then(|v| v.split_once('/'))
        .and_then(|(_, total)| total.parse().ok());
    (ok.then_some(load), processes)
}

/// `/proc/uptime`: seconds since boot, then idle seconds.
fn parse_uptime(text: &str) -> Option<u64> {
    let secs: f64 = text.split_whitespace().next()?.parse().ok()?;
    #[expect(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "checked finite and non-negative; `as` saturates"
    )]
    (secs.is_finite() && secs >= 0.0).then_some(secs as u64)
}

/// `/proc/diskstats`: sectors (512 bytes) read and written, summed over whole disks. Partitions,
/// loop, RAM and zram devices, device-mapper and RAID volumes are left out, since their traffic
/// is already counted on the disks under them.
fn parse_diskstats(text: &str) -> Option<(u64, u64)> {
    let mut read = 0u64;
    let mut written = 0u64;
    let mut any = false;
    for line in text.lines() {
        let fields: Vec<&str> = line.split_whitespace().collect();
        if fields.len() < 10 || !whole_disk(fields[2]) {
            continue;
        }
        let (Ok(r), Ok(w)) = (fields[5].parse::<u64>(), fields[9].parse::<u64>()) else {
            continue;
        };
        read = read.wrapping_add(r.wrapping_mul(512));
        written = written.wrapping_add(w.wrapping_mul(512));
        any = true;
    }
    any.then_some((read, written))
}

fn whole_disk(name: &str) -> bool {
    const VIRTUAL: [&str; 8] = ["loop", "ram", "zram", "dm-", "md", "sr", "fd", "nbd"];
    if VIRTUAL.iter().any(|prefix| name.starts_with(prefix)) {
        return false;
    }
    let ends_digit = name.bytes().last().is_some_and(|b| b.is_ascii_digit());
    // `nvme0n1p2`, `mmcblk0p1`: a `p` and digits after the disk's own digits.
    if name.starts_with("nvme") || name.starts_with("mmcblk") {
        return !name.rsplit_once('p').is_some_and(|(head, tail)| {
            head.bytes().last().is_some_and(|b| b.is_ascii_digit())
                && !tail.is_empty()
                && tail.bytes().all(|b| b.is_ascii_digit())
        });
    }
    // `sda1`, `vdb2`, `xvda1`, `hda3`: disks of these drivers end in a letter.
    !(ends_digit
        && ["sd", "vd", "hd", "xvd"]
            .iter()
            .any(|prefix| name.starts_with(prefix)))
}

/// `<zone type> <millidegrees>` lines: the CPU package sensor when one is named so, else the
/// hottest zone. Values outside -50..=150 °C are sensor noise and skipped.
fn parse_thermal(text: &str) -> Option<f32> {
    const CPU: [&str; 7] = [
        "x86_pkg_temp",
        "coretemp",
        "k10temp",
        "zenpower",
        "cpu",
        "soc",
        "tctl",
    ];
    let mut hottest: Option<f32> = None;
    let mut cpu: Option<f32> = None;
    for line in text.lines() {
        let Some((kind, milli)) = line.trim().rsplit_once(' ') else {
            continue;
        };
        let Ok(milli) = milli.parse::<i32>() else {
            continue;
        };
        #[expect(clippy::cast_precision_loss, reason = "millidegrees fit f32")]
        let celsius = milli as f32 / 1000.0;
        if !(-50.0..=150.0).contains(&celsius) {
            continue;
        }
        hottest = Some(hottest.map_or(celsius, |h| h.max(celsius)));
        let kind = kind.trim().to_ascii_lowercase();
        if cpu.is_none() && CPU.iter().any(|name| kind.contains(name)) {
            cpu = Some(celsius);
        }
    }
    cpu.or(hottest)
}

/// One capacity per line, in percent: their mean.
fn parse_battery(text: &str) -> Option<f32> {
    let (mut sum, mut count) = (0u32, 0u32);
    for value in text.split_whitespace() {
        if let Ok(pct) = value.parse::<u32>()
            && pct <= 100
        {
            sum += pct;
            count += 1;
        }
    }
    #[expect(clippy::cast_precision_loss, reason = "small integers")]
    (count > 0).then(|| sum as f32 / count as f32)
}

/// `cpu user nice system idle iowait irq softirq steal guest guest_nice`. Guest time is already
/// inside user time, so only the first eight count. Idle is `idle + iowait`.
fn parse_stat(stat: &str) -> Result<(u64, u64), StatsError> {
    let line = stat
        .lines()
        .find(|l| l.split_whitespace().next() == Some("cpu"))
        .ok_or(StatsError::Parse("/proc/stat"))?;
    busy_total(line)
}

/// One `cpu` or `cpuN` line.
fn busy_total(line: &str) -> Result<(u64, u64), StatsError> {
    const ERR: StatsError = StatsError::Parse("/proc/stat");
    let mut fields = [0u64; 8];
    let mut count = 0;
    for (slot, value) in fields.iter_mut().zip(line.split_whitespace().skip(1)) {
        *slot = value.parse().map_err(|_| ERR)?;
        count += 1;
    }
    // Kernels before 2.6 print only four fields.
    if count < 4 {
        return Err(ERR);
    }
    let total = fields
        .iter()
        .try_fold(0u64, |acc, v| acc.checked_add(*v))
        .ok_or(ERR)?;
    let idle = fields[3].checked_add(fields[4]).ok_or(ERR)?;
    let busy = total.checked_sub(idle).ok_or(ERR)?;
    Ok((busy, total))
}

/// Total and available memory, then swap total and free when the kernel lists them.
type Memory = (u64, u64, Option<(u64, u64)>);

/// Parses `/proc/meminfo` into [`Memory`].
fn parse_meminfo(meminfo: &str) -> Result<Memory, StatsError> {
    const ERR: StatsError = StatsError::Parse("/proc/meminfo");
    let mut total = None;
    let mut available = None;
    let mut free = None;
    let mut swap_total = None;
    let mut swap_free = None;
    for line in meminfo.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let slot = match key.trim() {
            "MemTotal" => &mut total,
            "MemAvailable" => &mut available,
            "MemFree" => &mut free,
            "SwapTotal" => &mut swap_total,
            "SwapFree" => &mut swap_free,
            _ => continue,
        };
        let value = rest.split_whitespace().next().ok_or(ERR)?;
        *slot = Some(value.parse::<u64>().map_err(|_| ERR)?);
    }
    let total = total.ok_or(ERR)?;
    // Kernels before 3.14 have no MemAvailable: free memory is the closest value.
    let available = available.or(free).ok_or(ERR)?.min(total);
    let swap = swap_total
        .zip(swap_free)
        .map(|(total, free)| (total, free.min(total)));
    Ok((total, available, swap))
}

/// Two header lines, then `name: rx_bytes rx_packets ... (8 fields) tx_bytes ...`.
fn parse_net_dev(net_dev: &str) -> Result<(u64, u64), StatsError> {
    const ERR: StatsError = StatsError::Parse("/proc/net/dev");
    let mut lines = net_dev.lines();
    let header = lines.next().ok_or(ERR)?;
    if !header.contains('|') {
        return Err(ERR);
    }
    lines.next().ok_or(ERR)?;
    let (mut rx, mut tx) = (0u64, 0u64);
    for line in lines {
        if line.trim().is_empty() {
            continue;
        }
        let (name, counters) = line.split_once(':').ok_or(ERR)?;
        if name.trim() == "lo" {
            continue;
        }
        let mut fields = counters.split_whitespace();
        let rx_bytes: u64 = fields.next().ok_or(ERR)?.parse().map_err(|_| ERR)?;
        let tx_bytes: u64 = fields.nth(7).ok_or(ERR)?.parse().map_err(|_| ERR)?;
        // Sums wrap like the kernel counters do; `rates` turns a wrap into 0.
        rx = rx.wrapping_add(rx_bytes);
        tx = tx.wrapping_add(tx_bytes);
    }
    Ok((rx, tx))
}

/// `df -kP /`: a header, then `fs total used available capacity mount`. The filesystem name may
/// hold spaces, so fields count from the right. The total is used plus available, as `df`
/// computes its capacity column.
fn parse_df(df: &str) -> Result<(u64, u64), StatsError> {
    const ERR: StatsError = StatsError::Parse("df");
    let line = df
        .lines()
        .filter(|l| !l.trim().is_empty())
        .nth(1)
        .ok_or(ERR)?;
    let fields: Vec<&str> = line.split_whitespace().collect();
    let n = fields.len();
    if n < 6 {
        return Err(ERR);
    }
    let used: u64 = fields[n - 4].parse().map_err(|_| ERR)?;
    let available: u64 = fields[n - 3].parse().map_err(|_| ERR)?;
    Ok((used.saturating_add(available), available))
}
