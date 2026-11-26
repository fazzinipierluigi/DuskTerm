//! Priority class and memory limit of a started process, on Windows: `SetPriorityClass` and a
//! Job Object with a job memory limit, assigned right after the spawn. Children the process
//! starts later are in the same job. Elsewhere the limits are not applied here: Linux puts
//! `nice`, `ionice` and `systemd-run` before the command instead.
//!
//! Nothing is raised beyond what the user may set: a refused call is logged and the process
//! keeps running as it started.

/// The CPU priority class of a started process.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum PriorityClass {
    #[default]
    Normal,
    AboveNormal,
    High,
}

/// What [`crate::PtySession::spawn`] sets on the process it starts.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct ProcessLimits {
    pub priority: PriorityClass,
    /// The whole job's committed memory cap, in MiB.
    pub memory_limit_mib: Option<u32>,
}

impl ProcessLimits {
    /// Whether anything is to be set.
    #[must_use]
    pub const fn is_set(&self) -> bool {
        !matches!(self.priority, PriorityClass::Normal) || self.memory_limit_mib.is_some()
    }
}

/// Applies `limits` to process `pid`. Returns what could not be applied.
pub(crate) fn apply(pid: u32, limits: &ProcessLimits) -> Vec<String> {
    if !limits.is_set() {
        return Vec::new();
    }
    imp::apply(pid, limits)
}

#[cfg(windows)]
#[allow(unsafe_code)]
mod imp {
    use super::{PriorityClass, ProcessLimits};
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_JOB_MEMORY,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    };
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, OpenProcess, PROCESS_SET_INFORMATION,
        PROCESS_SET_QUOTA, PROCESS_TERMINATE, SetPriorityClass,
    };

    /// Closes a handle when dropped.
    struct Owned(HANDLE);

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful Win32 call and is closed once here.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn last_error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    pub(super) fn apply(pid: u32, limits: &ProcessLimits) -> Vec<String> {
        let mut failed = Vec::new();
        // SAFETY: plain call; a null handle is checked.
        let process = unsafe {
            OpenProcess(
                PROCESS_SET_INFORMATION | PROCESS_SET_QUOTA | PROCESS_TERMINATE,
                0,
                pid,
            )
        };
        if process.is_null() {
            failed.push(last_error("OpenProcess"));
            return failed;
        }
        let process = Owned(process);
        let class = match limits.priority {
            PriorityClass::Normal => None,
            PriorityClass::AboveNormal => Some(ABOVE_NORMAL_PRIORITY_CLASS),
            PriorityClass::High => Some(HIGH_PRIORITY_CLASS),
        };
        // SAFETY: a live process handle opened with PROCESS_SET_INFORMATION.
        if let Some(class) = class
            && unsafe { SetPriorityClass(process.0, class) } == 0
        {
            failed.push(last_error("SetPriorityClass"));
        }
        if let Some(mib) = limits.memory_limit_mib {
            // SAFETY: an unnamed job with default security; a null handle is checked.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                failed.push(last_error("CreateJobObjectW"));
                return failed;
            }
            // Closing the handle leaves the job alive while the process is in it.
            let job = Owned(job);
            // SAFETY: an all-zero JOBOBJECT_EXTENDED_LIMIT_INFORMATION is valid.
            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_JOB_MEMORY;
            info.JobMemoryLimit =
                usize::try_from(u64::from(mib) * 1024 * 1024).unwrap_or(usize::MAX);
            let size = u32::try_from(std::mem::size_of_val(&info)).unwrap_or(0);
            // SAFETY: a live job handle and a valid buffer of `size` bytes for this class.
            let set = unsafe {
                SetInformationJobObject(
                    job.0,
                    JobObjectExtendedLimitInformation,
                    (&raw const info).cast(),
                    size,
                )
            };
            if set == 0 {
                failed.push(last_error("SetInformationJobObject"));
            // SAFETY: live job and process handles.
            } else if unsafe { AssignProcessToJobObject(job.0, process.0) } == 0 {
                failed.push(last_error("AssignProcessToJobObject"));
            }
        }
        failed
    }
}

#[cfg(not(windows))]
mod imp {
    use super::ProcessLimits;

    pub(super) fn apply(_: u32, _: &ProcessLimits) -> Vec<String> {
        Vec::new()
    }
}
