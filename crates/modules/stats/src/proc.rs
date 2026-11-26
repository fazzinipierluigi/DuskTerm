//! Parsing of Linux `/proc` text and `df -kP` output. The text may come from an untrusted
//! remote server: every number is checked and nothing panics.

use std::time::Instant;

use crate::{Snapshot, StatsError};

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
    let disk = parse_df(df)?;
    parse_with_disk(stat, meminfo, net_dev, disk)
}

/// As [`parse_proc`], with the disk's total and free KiB already known.
pub(crate) fn parse_with_disk(
    stat: &str,
    meminfo: &str,
    net_dev: &str,
    (disk_total_kib, disk_free_kib): (u64, u64),
) -> Result<Snapshot, StatsError> {
    let (cpu_busy, cpu_total) = parse_stat(stat)?;
    let (mem_total_kib, mem_available_kib) = parse_meminfo(meminfo)?;
    let (net_rx, net_tx) = parse_net_dev(net_dev)?;
    Ok(Snapshot {
        cpu_busy,
        cpu_total,
        mem_total_kib,
        mem_available_kib,
        disk_total_kib,
        disk_free_kib,
        net_rx,
        net_tx,
        net_ok: true,
        at: Instant::now(),
    })
}

/// `cpu user nice system idle iowait irq softirq steal guest guest_nice`. Guest time is already
/// inside user time, so only the first eight count. Idle is `idle + iowait`.
fn parse_stat(stat: &str) -> Result<(u64, u64), StatsError> {
    const ERR: StatsError = StatsError::Parse("/proc/stat");
    let line = stat
        .lines()
        .find(|l| l.split_whitespace().next() == Some("cpu"))
        .ok_or(ERR)?;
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

fn parse_meminfo(meminfo: &str) -> Result<(u64, u64), StatsError> {
    const ERR: StatsError = StatsError::Parse("/proc/meminfo");
    let mut total = None;
    let mut available = None;
    let mut free = None;
    for line in meminfo.lines() {
        let Some((key, rest)) = line.split_once(':') else {
            continue;
        };
        let slot = match key.trim() {
            "MemTotal" => &mut total,
            "MemAvailable" => &mut available,
            "MemFree" => &mut free,
            _ => continue,
        };
        let value = rest.split_whitespace().next().ok_or(ERR)?;
        *slot = Some(value.parse::<u64>().map_err(|_| ERR)?);
    }
    let total = total.ok_or(ERR)?;
    // Kernels before 3.14 have no MemAvailable: free memory is the closest value.
    let available = available.or(free).ok_or(ERR)?.min(total);
    Ok((total, available))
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
