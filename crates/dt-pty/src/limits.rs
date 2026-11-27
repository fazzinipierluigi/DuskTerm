//! Priority class and memory limit of a started process, on Windows: `SetPriorityClass` and a
//! Job Object with a job memory limit. The process is created suspended, put in the job and
//! given its priority, and only then resumed (`CommandBuilder::before_resume`, a patch to the
//! vendored portable-pty), so the limits hold from its first instruction and every process it
//! starts is in the same job. Elsewhere the limits are not applied here: Linux puts `nice`,
//! `ionice` and `systemd-run` before the command instead.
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

/// Makes `command` start suspended and get `limits` before it runs (Windows). Nothing to set,
/// or another system: the command is left as it is.
#[cfg(windows)]
pub(crate) fn before_resume(command: &mut portable_pty::CommandBuilder, limits: &ProcessLimits) {
    let Some(prepared) = imp::Prepared::new(limits) else {
        return;
    };
    for error in &prepared.failed {
        tracing::warn!(%error, "process limit not applied");
    }
    command.before_resume(move |process| {
        for error in prepared.apply(process.cast()) {
            tracing::warn!(%error, "process limit not applied");
        }
    });
}

#[cfg(not(windows))]
pub(crate) fn before_resume(_: &mut portable_pty::CommandBuilder, _: &ProcessLimits) {}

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
        ABOVE_NORMAL_PRIORITY_CLASS, HIGH_PRIORITY_CLASS, SetPriorityClass,
    };

    /// Closes a handle when dropped.
    struct Owned(HANDLE);

    // SAFETY: a job object handle may be used and closed from any thread.
    unsafe impl Send for Owned {}
    // SAFETY: as above; the handle is only passed to thread-safe Win32 calls.
    unsafe impl Sync for Owned {}

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the handle came from a successful Win32 call and is closed once here.
            unsafe { CloseHandle(self.0) };
        }
    }

    fn last_error(what: &str) -> String {
        format!("{what}: {}", std::io::Error::last_os_error())
    }

    /// The job (with its memory limit set) and the priority class, ready before the spawn.
    pub(crate) struct Prepared {
        job: Option<Owned>,
        class: Option<u32>,
        /// What could not be prepared, to log once.
        pub(crate) failed: Vec<String>,
    }

    impl Prepared {
        /// `None` when there is nothing to set.
        pub(crate) fn new(limits: &ProcessLimits) -> Option<Self> {
            if !limits.is_set() {
                return None;
            }
            let class = match limits.priority {
                PriorityClass::Normal => None,
                PriorityClass::AboveNormal => Some(ABOVE_NORMAL_PRIORITY_CLASS),
                PriorityClass::High => Some(HIGH_PRIORITY_CLASS),
            };
            let mut failed = Vec::new();
            let job = match limits.memory_limit_mib.map(memory_job) {
                Some(Ok(job)) => Some(job),
                Some(Err(error)) => {
                    failed.push(error);
                    None
                }
                None => None,
            };
            Some(Self { job, class, failed })
        }

        /// Puts the suspended `process` in the job and sets its priority. Returns what could not
        /// be applied; the process runs either way.
        pub(crate) fn apply(&self, process: HANDLE) -> Vec<String> {
            let mut failed = Vec::new();
            // SAFETY: a live process handle with all access, from CreateProcessW.
            if let Some(class) = self.class
                && unsafe { SetPriorityClass(process, class) } == 0
            {
                failed.push(last_error("SetPriorityClass"));
            }
            // SAFETY: live job and process handles.
            if let Some(job) = &self.job
                && unsafe { AssignProcessToJobObject(job.0, process) } == 0
            {
                failed.push(last_error("AssignProcessToJobObject"));
            }
            failed
        }
    }

    /// An unnamed job whose processes may commit at most `mib` MiB together. Closing its handle
    /// leaves the job alive while a process is in it.
    fn memory_job(mib: u32) -> Result<Owned, String> {
        // SAFETY: an unnamed job with default security; a null handle is checked.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() {
            return Err(last_error("CreateJobObjectW"));
        }
        let job = Owned(job);
        // SAFETY: an all-zero JOBOBJECT_EXTENDED_LIMIT_INFORMATION is valid.
        let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = unsafe { std::mem::zeroed() };
        info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_JOB_MEMORY;
        info.JobMemoryLimit = usize::try_from(u64::from(mib) * 1024 * 1024).unwrap_or(usize::MAX);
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
            return Err(last_error("SetInformationJobObject"));
        }
        Ok(job)
    }
}

#[cfg(all(test, windows))]
#[allow(unsafe_code, clippy::unwrap_used)]
mod tests {
    use super::{PriorityClass, ProcessLimits, imp::Prepared};
    use std::os::windows::io::AsRawHandle as _;
    use std::os::windows::process::CommandExt as _;
    use windows_sys::Win32::System::JobObjects::IsProcessInJob;
    use windows_sys::Win32::System::Threading::{
        ABOVE_NORMAL_PRIORITY_CLASS, CREATE_SUSPENDED, GetPriorityClass,
    };

    #[test]
    fn a_suspended_process_joins_the_job_before_it_runs() {
        let mut child = std::process::Command::new("cmd.exe")
            .args(["/c", "exit 5"])
            .creation_flags(CREATE_SUSPENDED)
            .spawn()
            .unwrap();
        let limits = ProcessLimits {
            priority: PriorityClass::AboveNormal,
            memory_limit_mib: Some(256),
        };
        let prepared = Prepared::new(&limits).unwrap();
        let process = child.as_raw_handle();
        let failed = prepared.apply(process);
        assert!(failed.is_empty(), "{failed:?}");
        let mut in_job = 0;
        // SAFETY: a live process handle owned by `child`.
        let asked = unsafe { IsProcessInJob(process, std::ptr::null_mut(), &raw mut in_job) };
        assert!(asked != 0 && in_job != 0);
        // SAFETY: as above.
        assert_eq!(
            unsafe { GetPriorityClass(process) },
            ABOVE_NORMAL_PRIORITY_CLASS
        );
        // Still suspended: its `exit 5` has not run.
        assert!(child.try_wait().unwrap().is_none());
        child.kill().unwrap();
        let _ = child.wait();
    }

    #[test]
    fn nothing_to_set_prepares_nothing() {
        assert!(Prepared::new(&ProcessLimits::default()).is_none());
    }
}
