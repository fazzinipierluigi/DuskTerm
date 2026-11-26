//! Samples of the local machine.

use crate::{Needs, Snapshot, StatsError};

/// Reads CPU, memory, disk and network once: [`local_sample`] with [`Needs::BASE`].
///
/// # Errors
/// An unreadable or malformed source, or [`StatsError::Unsupported`] on other platforms.
pub fn local_snapshot() -> Result<Snapshot, StatsError> {
    imp::snapshot(Needs::BASE)
}

/// Reads the local counters `needs` names, and nothing else. Linux reads `/proc`, `/sys` and
/// `statvfs("/")`. Windows uses `GetSystemTimes`, `GlobalMemoryStatusEx`,
/// `GetDiskFreeSpaceExW` on the system drive, `GetIfTable2`, `K32GetPerformanceInfo` (swap as the
/// page file's share of the commit charge, processes), `GetTickCount64` and
/// `GetSystemPowerStatus`; it has no load average, per-core times, disk counters or temperature
/// without a heavier API, so those stay "not available".
///
/// # Errors
/// An unreadable or malformed CPU, memory or network source, or [`StatsError::Unsupported`] on
/// other platforms. A missing sensor, battery or disk counter is `None`, not an error.
pub fn local_sample(needs: Needs) -> Result<Snapshot, StatsError> {
    imp::snapshot(needs)
}

#[cfg(target_os = "linux")]
mod imp {
    use crate::proc::{Sources, build};
    use crate::{Needs, Snapshot, StatsError};

    fn read(path: &'static str) -> Result<String, StatsError> {
        std::fs::read_to_string(path).map_err(|source| StatsError::Io { what: path, source })
    }

    pub(super) fn snapshot(needs: Needs) -> Result<Snapshot, StatsError> {
        let stat = needs.cpu().then(|| read("/proc/stat")).transpose()?;
        // The total line alone, unless the cores are shown.
        let stat = stat.map(|text| {
            if needs.cores() {
                text
            } else {
                text.lines().next().unwrap_or_default().to_owned()
            }
        });
        let meminfo = needs.mem().then(|| read("/proc/meminfo")).transpose()?;
        let net_dev = needs.net().then(|| read("/proc/net/dev")).transpose()?;
        let disk = needs.disk().then(root_disk).transpose()?;
        // Optional sources: a missing file is "not available".
        let optional = |on: bool, path: &'static str| on.then(|| read(path).ok()).flatten();
        let loadavg = optional(needs.load(), "/proc/loadavg");
        let uptime = optional(needs.uptime(), "/proc/uptime");
        let diskstats = optional(needs.disk_io(), "/proc/diskstats");
        let thermal = needs.thermal().then(thermal);
        let battery = needs.battery().then(battery);
        build(
            &Sources {
                stat: stat.as_deref(),
                meminfo: meminfo.as_deref(),
                net_dev: net_dev.as_deref(),
                df: None,
                loadavg: loadavg.as_deref(),
                uptime: uptime.as_deref(),
                diskstats: diskstats.as_deref(),
                thermal: thermal.as_deref(),
                battery: battery.as_deref(),
            },
            disk,
        )
    }

    /// A small file under `/sys`, trimmed; `None` when unreadable.
    fn sys(path: &std::path::Path) -> Option<String> {
        std::fs::read_to_string(path)
            .ok()
            .map(|text| text.trim().to_owned())
    }

    /// `<type> <millidegrees>` lines from the thermal zones, else from the hwmon chips (their
    /// `name` stands for the type), as the remote script prints them.
    fn thermal() -> String {
        let mut out = String::new();
        for (dir, kind, temp) in [
            ("/sys/class/thermal", "type", "temp"),
            ("/sys/class/hwmon", "name", "temp1_input"),
        ] {
            let Ok(entries) = std::fs::read_dir(dir) else {
                continue;
            };
            // Bounded: a machine has a few dozen sensors at most.
            for entry in entries.flatten().take(64) {
                let path = entry.path();
                if let (Some(kind), Some(temp)) = (sys(&path.join(kind)), sys(&path.join(temp))) {
                    out.push_str(&kind);
                    out.push(' ');
                    out.push_str(&temp);
                    out.push('\n');
                }
            }
            if !out.is_empty() {
                break;
            }
        }
        out
    }

    /// One capacity line per battery in `/sys/class/power_supply`.
    fn battery() -> String {
        let mut out = String::new();
        let Ok(entries) = std::fs::read_dir("/sys/class/power_supply") else {
            return out;
        };
        for entry in entries.flatten().take(16) {
            let path = entry.path();
            if sys(&path.join("type")).as_deref() == Some("Battery")
                && let Some(capacity) = sys(&path.join("capacity"))
            {
                out.push_str(&capacity);
                out.push('\n');
            }
        }
        out
    }

    fn root_disk() -> Result<(u64, u64), StatsError> {
        let vfs = rustix::fs::statvfs("/").map_err(|e| StatsError::Io {
            what: "statvfs /",
            source: e.into(),
        })?;
        let kib = |blocks: u64| blocks.saturating_mul(vfs.f_frsize) / 1024;
        // As `df`: used plus available, so root's reserve is not counted as free or as used.
        let used = kib(vfs.f_blocks.saturating_sub(vfs.f_bfree));
        let available = kib(vfs.f_bavail);
        Ok((used.saturating_add(available), available))
    }
}

// Win32 has no safe binding in the lock file; every block states its contract.
#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use std::time::Instant;

    use windows_sys::Win32::Foundation::{FILETIME, NO_ERROR};
    use windows_sys::Win32::NetworkManagement::IpHelper::{
        FreeMibTable, GetIfTable2, IF_TYPE_SOFTWARE_LOOPBACK, MIB_IF_ROW2, MIB_IF_TABLE2,
    };
    use windows_sys::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows_sys::Win32::System::ProcessStatus::{
        K32GetPerformanceInfo, PERFORMANCE_INFORMATION,
    };
    use windows_sys::Win32::System::SystemInformation::{
        GetSystemWindowsDirectoryW, GetTickCount64, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    use crate::{Needs, Snapshot, StatsError};

    fn os_error(what: &'static str) -> StatsError {
        StatsError::Io {
            what,
            source: std::io::Error::last_os_error(),
        }
    }

    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }

    pub(super) fn snapshot(needs: Needs) -> Result<Snapshot, StatsError> {
        let mut snap = Snapshot::empty(Instant::now());
        if needs.cpu() {
            (snap.cpu_busy, snap.cpu_total) = cpu()?;
        }
        if needs.mem() {
            (snap.mem_total_kib, snap.mem_available_kib) = memory()?;
        }
        if needs.disk() {
            (snap.disk_total_kib, snap.disk_free_kib) = disk()?;
        }
        if needs.net() {
            // A failing interface table costs the network field only.
            match network() {
                Ok((rx, tx)) => (snap.net_rx, snap.net_tx, snap.net_ok) = (rx, tx, true),
                Err(error) => tracing::debug!(%error, "network counters unavailable"),
            }
        }
        if (needs.mem() || needs.load())
            && let Some(info) = performance()
        {
            if needs.mem() {
                snap.swap = page_file(&info);
            }
            if needs.load() {
                snap.processes = Some(info.ProcessCount);
            }
        }
        if needs.uptime() {
            // SAFETY: no arguments, no preconditions.
            snap.uptime_s = Some(unsafe { GetTickCount64() } / 1000);
        }
        if needs.battery() {
            snap.battery_percent = battery();
        }
        Ok(snap)
    }

    fn performance() -> Option<PERFORMANCE_INFORMATION> {
        // SAFETY: an all-zero PERFORMANCE_INFORMATION is a valid value of a plain C struct.
        let mut info: PERFORMANCE_INFORMATION = unsafe { std::mem::zeroed() };
        #[expect(
            clippy::cast_possible_truncation,
            reason = "the struct is about 100 bytes"
        )]
        let len = std::mem::size_of::<PERFORMANCE_INFORMATION>() as u32;
        info.cb = len;
        // SAFETY: `info` is valid and writable for `len` bytes, the size the call is given.
        let ok = unsafe { K32GetPerformanceInfo(&raw mut info, len) };
        (ok != 0).then_some(info)
    }

    /// The page file as swap: the commit limit beyond physical memory is its size, and the
    /// commit charge beyond the memory in use is what it holds. An approximation, as Task
    /// Manager's "Committed" is; `None` without a page file.
    fn page_file(info: &PERFORMANCE_INFORMATION) -> Option<(u64, u64)> {
        let page = info.PageSize as u64;
        let pages = |n: usize| (n as u64).saturating_mul(page) / 1024;
        let total = pages(info.CommitLimit).saturating_sub(pages(info.PhysicalTotal));
        if total == 0 {
            return None;
        }
        let in_use = pages(info.PhysicalTotal).saturating_sub(pages(info.PhysicalAvailable));
        let used = pages(info.CommitTotal).saturating_sub(in_use).min(total);
        Some((total, total - used))
    }

    /// `None` without a battery or when its charge is unknown.
    fn battery() -> Option<f32> {
        const NO_BATTERY: u8 = 128;
        const UNKNOWN: u8 = 255;
        let mut status = SYSTEM_POWER_STATUS::default();
        // SAFETY: `status` is a valid, writable SYSTEM_POWER_STATUS owned by this frame.
        let ok = unsafe { GetSystemPowerStatus(&raw mut status) };
        (ok != 0
            && status.BatteryFlag & NO_BATTERY == 0
            && status.BatteryFlag != UNKNOWN
            && status.BatteryLifePercent <= 100)
            .then(|| f32::from(status.BatteryLifePercent))
    }

    /// Kernel time includes idle time.
    fn cpu() -> Result<(u64, u64), StatsError> {
        let zero = FILETIME {
            dwLowDateTime: 0,
            dwHighDateTime: 0,
        };
        let (mut idle, mut kernel, mut user) = (zero, zero, zero);
        // SAFETY: the three pointers are valid, writable FILETIME values owned by this frame.
        let ok = unsafe { GetSystemTimes(&raw mut idle, &raw mut kernel, &raw mut user) };
        if ok == 0 {
            return Err(os_error("GetSystemTimes"));
        }
        let total = ticks(kernel).saturating_add(ticks(user));
        let busy = total.saturating_sub(ticks(idle));
        Ok((busy, total))
    }

    fn memory() -> Result<(u64, u64), StatsError> {
        // SAFETY: an all-zero MEMORYSTATUSEX is a valid value of a plain C struct.
        let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
        #[expect(clippy::cast_possible_truncation, reason = "the struct is 64 bytes")]
        let len = std::mem::size_of::<MEMORYSTATUSEX>() as u32;
        status.dwLength = len;
        // SAFETY: `status` is valid and writable, with `dwLength` set as the API requires.
        let ok = unsafe { GlobalMemoryStatusEx(&raw mut status) };
        if ok == 0 {
            return Err(os_error("GlobalMemoryStatusEx"));
        }
        let total = status.ullTotalPhys / 1024;
        Ok((total, (status.ullAvailPhys / 1024).min(total)))
    }

    /// The drive that holds the Windows directory, `C:\` when it cannot be read.
    fn disk() -> Result<(u64, u64), StatsError> {
        let mut dir = [0u16; 260];
        #[expect(clippy::cast_possible_truncation, reason = "260 fits u32")]
        let cap = dir.len() as u32;
        // SAFETY: `dir` is a writable buffer of exactly `cap` UTF-16 units; the call writes at
        // most `cap` units and returns the length.
        let n = unsafe { GetSystemWindowsDirectoryW(dir.as_mut_ptr(), cap) };
        let mut root = [u16::from(b'C'), u16::from(b':'), u16::from(b'\\'), 0];
        if n >= 2 && n < cap && dir[1] == u16::from(b':') {
            root[0] = dir[0];
        }
        let (mut available, mut total, mut free) = (0u64, 0u64, 0u64);
        // SAFETY: `root` is a NUL-terminated 4-unit path; the three out pointers are valid,
        // writable u64 values owned by this frame.
        let ok = unsafe {
            GetDiskFreeSpaceExW(
                root.as_ptr(),
                &raw mut available,
                &raw mut total,
                &raw mut free,
            )
        };
        if ok == 0 {
            return Err(os_error("GetDiskFreeSpaceExW"));
        }
        // As `df`: used plus what this user may still write.
        let used = total.saturating_sub(free) / 1024;
        let available = available / 1024;
        Ok((used.saturating_add(available), available))
    }

    /// Owns a table returned by `GetIfTable2` and frees it with `FreeMibTable` on every path.
    struct IfTable(*mut MIB_IF_TABLE2);

    impl Drop for IfTable {
        fn drop(&mut self) {
            if !self.0.is_null() {
                // SAFETY: a non-null pointer was written by GetIfTable2 and is freed only here,
                // once; no slice into it outlives the guard.
                unsafe { FreeMibTable(self.0.cast()) };
            }
        }
    }

    impl IfTable {
        fn rows(&self) -> &[MIB_IF_ROW2] {
            // SAFETY: a non-null table from GetIfTable2 holds `NumEntries` rows laid out from
            // `Table` and stays valid until the guard drops; the slice borrows the guard.
            unsafe {
                let count = (*self.0).NumEntries as usize;
                std::slice::from_raw_parts(
                    (&raw const (*self.0).Table).cast::<MIB_IF_ROW2>(),
                    count,
                )
            }
        }
    }

    /// Hardware interfaces only: filter and virtual entries repeat the same traffic.
    fn network() -> Result<(u64, u64), StatsError> {
        const HARDWARE: u8 = 0x1;
        const FILTER: u8 = 0x2;
        let mut raw: *mut MIB_IF_TABLE2 = std::ptr::null_mut();
        // SAFETY: `raw` is a valid out pointer; the guard below frees what it receives.
        let rc = unsafe { GetIfTable2(&raw mut raw) };
        let table = IfTable(raw);
        if rc != NO_ERROR || table.0.is_null() {
            return Err(StatsError::Io {
                what: "GetIfTable2",
                #[expect(clippy::cast_possible_wrap, reason = "Win32 error codes fit i32")]
                source: std::io::Error::from_raw_os_error(rc as i32),
            });
        }
        let (mut rx, mut tx) = (0u64, 0u64);
        for row in table.rows() {
            let flags = row.InterfaceAndOperStatusFlags._bitfield;
            if row.Type == IF_TYPE_SOFTWARE_LOOPBACK || flags & HARDWARE == 0 || flags & FILTER != 0
            {
                continue;
            }
            rx = rx.wrapping_add(row.InOctets);
            tx = tx.wrapping_add(row.OutOctets);
        }
        Ok((rx, tx))
    }
}

#[cfg(not(any(target_os = "linux", windows)))]
mod imp {
    use crate::{Needs, Snapshot, StatsError};

    pub(super) fn snapshot(_: Needs) -> Result<Snapshot, StatsError> {
        Err(StatsError::Unsupported)
    }
}
