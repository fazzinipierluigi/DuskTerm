//! Samples of the local machine.

use crate::{Snapshot, StatsError};

/// Reads the local counters once. Linux reads `/proc` and `statvfs("/")`; Windows uses
/// `GetSystemTimes`, `GlobalMemoryStatusEx`, `GetDiskFreeSpaceExW` on the system drive and
/// `GetIfTable2`.
///
/// # Errors
/// An unreadable or malformed source, or [`StatsError::Unsupported`] on other platforms.
pub fn local_snapshot() -> Result<Snapshot, StatsError> {
    imp::snapshot()
}

#[cfg(target_os = "linux")]
mod imp {
    use crate::proc::parse_with_disk;
    use crate::{Snapshot, StatsError};

    fn read(path: &'static str) -> Result<String, StatsError> {
        std::fs::read_to_string(path).map_err(|source| StatsError::Io { what: path, source })
    }

    pub(super) fn snapshot() -> Result<Snapshot, StatsError> {
        let stat = read("/proc/stat")?;
        let first = stat.lines().next().unwrap_or_default();
        let meminfo = read("/proc/meminfo")?;
        let net_dev = read("/proc/net/dev")?;
        parse_with_disk(first, &meminfo, &net_dev, root_disk()?)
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
    use windows_sys::Win32::System::SystemInformation::{
        GetSystemWindowsDirectoryW, GlobalMemoryStatusEx, MEMORYSTATUSEX,
    };
    use windows_sys::Win32::System::Threading::GetSystemTimes;

    use crate::{Snapshot, StatsError};

    fn os_error(what: &'static str) -> StatsError {
        StatsError::Io {
            what,
            source: std::io::Error::last_os_error(),
        }
    }

    fn ticks(t: FILETIME) -> u64 {
        (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime)
    }

    pub(super) fn snapshot() -> Result<Snapshot, StatsError> {
        let (cpu_busy, cpu_total) = cpu()?;
        let (mem_total_kib, mem_available_kib) = memory()?;
        let (disk_total_kib, disk_free_kib) = disk()?;
        // A failing interface table costs the network field only.
        let ((net_rx, net_tx), net_ok) = match network() {
            Ok(counters) => (counters, true),
            Err(error) => {
                tracing::debug!(%error, "network counters unavailable");
                ((0, 0), false)
            }
        };
        Ok(Snapshot {
            cpu_busy,
            cpu_total,
            mem_total_kib,
            mem_available_kib,
            disk_total_kib,
            disk_free_kib,
            net_rx,
            net_tx,
            net_ok,
            at: Instant::now(),
        })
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
    use crate::{Snapshot, StatsError};

    pub(super) fn snapshot() -> Result<Snapshot, StatsError> {
        Err(StatsError::Unsupported)
    }
}
