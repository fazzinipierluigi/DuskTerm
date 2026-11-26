//! CPU and memory of one process tree: a pane's child (the shell or a harness) and every
//! descendant still running.
//!
//! Linux reads `/proc/<pid>/stat` of every process (to find the descendants) and
//! `/proc/<pid>/status` of the tree's; Windows walks a Toolhelp32 process snapshot and asks
//! `GetProcessTimes` and `K32GetProcessMemoryInfo` of each one in the tree. Neither system has
//! an unprivileged per-process network counter, so the bar shows that metric as "not
//! available".

use std::time::Instant;

/// CPU time and memory of a process tree at one instant.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcessSample {
    /// User plus system CPU time of every process in the tree, in `ticks_per_s` units.
    pub cpu_ticks: u64,
    pub ticks_per_s: u64,
    /// Resident memory of the tree (shared pages count in each process).
    pub rss_bytes: u64,
    /// Processes in the tree.
    pub count: u32,
    pub at: Instant,
}

/// The fields of `/proc/<pid>/stat` the tree needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct ProcStat {
    pub pid: u32,
    pub ppid: u32,
    /// `utime` plus `stime`, in clock ticks.
    pub cpu_ticks: u64,
}

/// One `/proc/<pid>/stat` line. The command name sits in parentheses and may hold spaces and
/// parentheses itself, so the fields are counted after the last `)`.
#[must_use]
pub fn parse_pid_stat(line: &str) -> Option<ProcStat> {
    let open = line.find(" (")?;
    let id = line[..open].trim().parse().ok()?;
    let close = line.rfind(')')?;
    let mut rest = line.get(close + 1..)?.split_ascii_whitespace();
    // state ppid pgrp session tty_nr tpgid flags minflt cminflt majflt cmajflt utime stime
    let _state = rest.next()?;
    let parent = rest.next()?.parse().ok()?;
    let mut rest = rest.skip(9);
    let utime: u64 = rest.next()?.parse().ok()?;
    let stime: u64 = rest.next()?.parse().ok()?;
    Some(ProcStat {
        pid: id,
        ppid: parent,
        cpu_ticks: utime.saturating_add(stime),
    })
}

/// `VmRSS` of a `/proc/<pid>/status`, in KiB; `None` for a kernel thread, which has none.
#[must_use]
pub fn parse_vm_rss_kib(status: &str) -> Option<u64> {
    status
        .lines()
        .find_map(|line| line.strip_prefix("VmRSS:"))
        .and_then(|rest| rest.split_ascii_whitespace().next())
        .and_then(|kib| kib.parse().ok())
}

/// The tree under `root` in `table`, with each member's resident KiB from `rss_kib`. `None`
/// when `root` is not in the table (it ended).
pub fn tree_sample(
    root: u32,
    table: &[ProcStat],
    rss_kib: impl Fn(u32) -> Option<u64>,
    ticks_per_s: u64,
    at: Instant,
) -> Option<ProcessSample> {
    let members = tree(root, table, |p| (p.pid, p.ppid))?;
    let mut sample = ProcessSample {
        cpu_ticks: 0,
        ticks_per_s,
        rss_bytes: 0,
        count: 0,
        at,
    };
    for index in members {
        let process = table[index];
        sample.cpu_ticks = sample.cpu_ticks.saturating_add(process.cpu_ticks);
        sample.rss_bytes = sample
            .rss_bytes
            .saturating_add(rss_kib(process.pid).unwrap_or(0).saturating_mul(1024));
        sample.count = sample.count.saturating_add(1);
    }
    Some(sample)
}

/// Indexes into `table` of `root` and its descendants; `None` without `root`. Bounded by the
/// table's size, so a parent loop in a racy listing cannot spin.
fn tree<T>(root: u32, table: &[T], ids: impl Fn(&T) -> (u32, u32)) -> Option<Vec<usize>> {
    let start = table.iter().position(|p| ids(p).0 == root)?;
    let mut members = vec![start];
    let mut seen = vec![false; table.len()];
    seen[start] = true;
    let mut next = 0;
    while next < members.len() {
        let parent = ids(&table[members[next]]).0;
        next += 1;
        for (index, process) in table.iter().enumerate() {
            let (child, its_parent) = ids(process);
            if !seen[index] && its_parent == parent && child != parent {
                seen[index] = true;
                members.push(index);
            }
        }
    }
    Some(members)
}

/// The tree's CPU use between two samples, in percent of one core (two busy cores are 200%).
/// A tree whose counter went down (a member ended) gives 0, not a negative value.
#[must_use]
pub fn process_cpu_percent(before: &ProcessSample, after: &ProcessSample) -> Option<f32> {
    let secs = after.at.saturating_duration_since(before.at).as_secs_f64();
    if secs <= 0.0 || after.ticks_per_s == 0 || before.ticks_per_s != after.ticks_per_s {
        return None;
    }
    let ticks = after.cpu_ticks.saturating_sub(before.cpu_ticks);
    #[expect(clippy::cast_precision_loss, reason = "tick counts fit f64")]
    let busy = ticks as f64 / after.ticks_per_s as f64;
    #[expect(clippy::cast_possible_truncation, reason = "a percentage fits f32")]
    let pct = (busy / secs * 100.0) as f32;
    Some(pct)
}

/// Samples the tree under `root_pid` on this machine; `None` when it ended or the platform has
/// no source.
#[must_use]
pub fn process_sample(root_pid: u32) -> Option<ProcessSample> {
    imp::sample(root_pid)
}

#[cfg(target_os = "linux")]
mod imp {
    use super::{ProcStat, ProcessSample, parse_pid_stat, parse_vm_rss_kib, tree_sample};

    pub(super) fn sample(root: u32) -> Option<ProcessSample> {
        let at = std::time::Instant::now();
        let table: Vec<ProcStat> = std::fs::read_dir("/proc")
            .ok()?
            .filter_map(Result::ok)
            .filter(|entry| {
                entry
                    .file_name()
                    .as_encoded_bytes()
                    .iter()
                    .all(u8::is_ascii_digit)
            })
            .filter_map(|entry| std::fs::read_to_string(entry.path().join("stat")).ok())
            .filter_map(|line| parse_pid_stat(&line))
            .collect();
        let ticks = rustix::param::clock_ticks_per_second();
        tree_sample(
            root,
            &table,
            |pid| {
                std::fs::read_to_string(format!("/proc/{pid}/status"))
                    .ok()
                    .and_then(|status| parse_vm_rss_kib(&status))
            },
            ticks,
            at,
        )
    }
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use super::{ProcessSample, tree};
    use windows_sys::Win32::Foundation::{CloseHandle, FILETIME, HANDLE, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS,
    };
    use windows_sys::Win32::System::Threading::{
        GetProcessTimes, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    };

    /// Closes a handle when dropped.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful Win32 call and is closed once here.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Every process's id and parent id.
    fn table() -> Option<Vec<(u32, u32)>> {
        // SAFETY: plain call; the result is checked before use.
        let snap = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) };
        if snap == INVALID_HANDLE_VALUE || snap.is_null() {
            return None;
        }
        let snap = Owned(snap);
        // SAFETY: an all-zero PROCESSENTRY32W is valid; dwSize is set before the call.
        let mut entry: PROCESSENTRY32W = unsafe { std::mem::zeroed() };
        entry.dwSize = u32::try_from(std::mem::size_of::<PROCESSENTRY32W>()).ok()?;
        let mut out = Vec::new();
        // SAFETY: `snap.0` is a live snapshot handle and `entry` a valid, sized buffer.
        let mut ok = unsafe { Process32FirstW(snap.0, &raw mut entry) };
        while ok != 0 && out.len() < 65_536 {
            out.push((entry.th32ProcessID, entry.th32ParentProcessID));
            // SAFETY: as above.
            ok = unsafe { Process32NextW(snap.0, &raw mut entry) };
        }
        Some(out)
    }

    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }

    /// CPU time in 100 ns units and the working set, of one process.
    fn usage(pid: u32) -> Option<(u64, u64)> {
        // SAFETY: plain call; a null handle is checked.
        let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
        if handle.is_null() {
            return None;
        }
        let handle = Owned(handle);
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut created, mut exited, mut kernel, mut user) = (zero, zero, zero, zero);
        // SAFETY: a live process handle and four valid FILETIME out-pointers.
        let ok = unsafe {
            GetProcessTimes(
                handle.0,
                &raw mut created,
                &raw mut exited,
                &raw mut kernel,
                &raw mut user,
            )
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: an all-zero PROCESS_MEMORY_COUNTERS is valid; cb is its size.
        let mut memory: PROCESS_MEMORY_COUNTERS = unsafe { std::mem::zeroed() };
        let size = u32::try_from(std::mem::size_of::<PROCESS_MEMORY_COUNTERS>()).ok()?;
        memory.cb = size;
        // SAFETY: a live process handle and a valid, sized buffer.
        let ok = unsafe { K32GetProcessMemoryInfo(handle.0, &raw mut memory, size) };
        let rss = if ok == 0 {
            0
        } else {
            u64::try_from(memory.WorkingSetSize).unwrap_or(u64::MAX)
        };
        Some((ticks(kernel).saturating_add(ticks(user)), rss))
    }

    pub(super) fn sample(root: u32) -> Option<ProcessSample> {
        let at = std::time::Instant::now();
        let table = table()?;
        let members = tree(root, &table, |p| *p)?;
        let mut sample = ProcessSample {
            cpu_ticks: 0,
            ticks_per_s: 10_000_000,
            rss_bytes: 0,
            count: 0,
            at,
        };
        for index in members {
            if let Some((cpu, rss)) = usage(table[index].0) {
                sample.cpu_ticks = sample.cpu_ticks.saturating_add(cpu);
                sample.rss_bytes = sample.rss_bytes.saturating_add(rss);
                sample.count = sample.count.saturating_add(1);
            }
        }
        Some(sample)
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    pub(super) fn sample(_: u32) -> Option<super::ProcessSample> {
        None
    }
}
