//! Launch acceleration, opt in per harness profile: CPU and IO priority, a memory cap and
//! cache folders for the harness's runtime.
//!
//! [`launch_plan`] only plans: the wrapper programs to put before the harness (Linux), the
//! environment to add, the priority class and Job Object limit the spawn code sets (Windows)
//! and notes for the user. Nothing here raises rights: a priority above normal that the system
//! refuses is a note, never a `sudo`.

use std::path::{Path, PathBuf};

use crate::OsFamily;

/// CPU priority of the harness's processes.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Priority {
    #[default]
    Normal,
    AboveNormal,
    High,
}

impl Priority {
    pub const ALL: [Self; 3] = [Self::Normal, Self::AboveNormal, Self::High];

    /// The name in the config file.
    #[must_use]
    pub const fn key(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::AboveNormal => "above-normal",
            Self::High => "high",
        }
    }

    #[must_use]
    pub fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|p| p.key() == key)
    }

    /// The niceness `nice -n` gets on Linux and macOS.
    #[must_use]
    pub const fn niceness(self) -> i8 {
        match self {
            Self::Normal => 0,
            Self::AboveNormal => -2,
            Self::High => -5,
        }
    }
}

/// A profile's acceleration settings. The default is off: the harness starts as any command.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Accel {
    pub cpu_priority: Priority,
    /// The highest best-effort IO priority (`ionice -c2 -n0`).
    pub io_priority: bool,
    pub memory_limit_mib: Option<u32>,
    /// Compile and package caches under `DuskTerm`'s cache folder, and a RAM-backed temporary
    /// folder when the system has one.
    pub cache_env: bool,
}

impl Accel {
    /// Whether any setting is on.
    #[must_use]
    pub const fn is_on(&self) -> bool {
        !matches!(self.cpu_priority, Priority::Normal)
            || self.io_priority
            || self.memory_limit_mib.is_some()
            || self.cache_env
    }
}

/// What a launch adds around the harness.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct LaunchPlan {
    /// Programs and arguments before the harness's own command line.
    pub wrapper: Vec<String>,
    /// Variables added to the harness's environment.
    pub env: Vec<(String, String)>,
    /// What the user should know: refusals to expect, settings this system cannot apply, and
    /// on Windows what the spawn code sets.
    pub notes: Vec<String>,
    /// The CPU priority asked for; on Windows the spawn code sets it as the priority class.
    pub priority: Priority,
    /// The Job Object memory limit the spawn code sets on Windows.
    pub job_memory_mib: Option<u32>,
}

/// What the machine offers, found by [`Host::detect`].
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Host {
    /// A RAM-backed folder for temporary files (`$XDG_RUNTIME_DIR` on Linux).
    pub ram_dir: Option<PathBuf>,
    /// `systemd-run` on `PATH` and a user session bus to reach the user's service manager.
    pub systemd_run: bool,
    pub nice: bool,
    pub ionice: bool,
}

impl Host {
    /// Looks at `PATH` and the runtime folder; starts no process.
    #[must_use]
    pub fn detect() -> Self {
        let on_path = |name: &str| {
            std::env::var_os("PATH").is_some_and(|path| {
                std::env::split_paths(&path)
                    .filter(|dir| !dir.as_os_str().is_empty())
                    .any(|dir| dir.join(name).is_file())
            })
        };
        let ram_dir = if cfg!(target_os = "linux") {
            std::env::var_os("XDG_RUNTIME_DIR")
                .map(PathBuf::from)
                .filter(|dir| dir.is_absolute() && dir.is_dir())
        } else {
            None
        };
        // `systemd-run --user` needs the user's service manager, reached over the session bus:
        // without one it fails and the harness would not start at all.
        let user_bus = std::env::var_os("DBUS_SESSION_BUS_ADDRESS").is_some_and(|a| !a.is_empty())
            || ram_dir.as_ref().is_some_and(|dir| dir.join("bus").exists());
        Self {
            systemd_run: cfg!(target_os = "linux") && user_bus && on_path("systemd-run"),
            ram_dir,
            nice: cfg!(unix) && on_path("nice"),
            ionice: cfg!(target_os = "linux") && on_path("ionice"),
        }
    }
}

/// The plan for `accel` on `os`, with caches under `cache_root`, on this machine.
#[must_use]
pub fn launch_plan(accel: &Accel, os: OsFamily, cache_root: &Path) -> LaunchPlan {
    if !accel.is_on() {
        return LaunchPlan::default();
    }
    launch_plan_on(accel, os, cache_root, &Host::detect())
}

/// [`launch_plan`] on a described machine.
#[must_use]
pub fn launch_plan_on(accel: &Accel, os: OsFamily, cache_root: &Path, host: &Host) -> LaunchPlan {
    let mut plan = LaunchPlan::default();
    if !accel.is_on() {
        return plan;
    }
    if accel.cache_env {
        let dir = cache_root.join("harness");
        let path = |name: &str| dir.join(name).to_string_lossy().into_owned();
        plan.env
            .push(("NODE_COMPILE_CACHE".to_owned(), path("node-compile-cache")));
        plan.env.push(("npm_config_cache".to_owned(), path("npm")));
        plan.env.push(("PIP_CACHE_DIR".to_owned(), path("pip")));
        if let Some(ram) = &host.ram_dir {
            let tmp = ram
                .join("duskterm-harness-tmp")
                .to_string_lossy()
                .into_owned();
            let key = if matches!(os, OsFamily::Windows) {
                "TEMP"
            } else {
                "TMPDIR"
            };
            plan.env.push((key.to_owned(), tmp));
        }
    }
    plan.priority = accel.cpu_priority;
    if matches!(os, OsFamily::Windows) {
        windows_plan(accel, &mut plan);
    } else {
        unix_plan(accel, os, host, &mut plan);
    }
    plan
}

fn windows_plan(accel: &Accel, plan: &mut LaunchPlan) {
    match accel.cpu_priority {
        Priority::Normal => {}
        Priority::AboveNormal => plan
            .notes
            .push("Priority class ABOVE_NORMAL_PRIORITY_CLASS".to_owned()),
        Priority::High => plan
            .notes
            .push("Priority class HIGH_PRIORITY_CLASS".to_owned()),
    }
    if let Some(limit) = accel.memory_limit_mib {
        plan.job_memory_mib = Some(limit);
        plan.notes
            .push(format!("Memory limit {limit} MiB through a Job Object"));
    }
    if accel.io_priority {
        plan.notes
            .push("IO priority: not available on Windows without administrator rights".to_owned());
    }
}

fn unix_plan(accel: &Accel, os: OsFamily, host: &Host, plan: &mut LaunchPlan) {
    if let Some(limit) = accel.memory_limit_mib {
        if host.systemd_run && matches!(os, OsFamily::Linux) {
            plan.wrapper.extend([
                "systemd-run".to_owned(),
                "--user".to_owned(),
                "--scope".to_owned(),
                "-p".to_owned(),
                format!("MemoryMax={limit}M"),
                "--quiet".to_owned(),
            ]);
        } else {
            plan.notes.push(
                "Memory limit: not available, it needs systemd-run with a user session".to_owned(),
            );
        }
    }
    let niceness = accel.cpu_priority.niceness();
    if niceness != 0 {
        if host.nice {
            plan.wrapper
                .extend(["nice".to_owned(), "-n".to_owned(), niceness.to_string()]);
            plan.notes.push(
                "A priority above normal needs CAP_SYS_NICE: without it nice prints a refusal and the harness runs at normal priority".to_owned(),
            );
        } else {
            plan.notes
                .push("CPU priority: not available, nice is not installed".to_owned());
        }
    }
    if accel.io_priority {
        if host.ionice && matches!(os, OsFamily::Linux) {
            plan.wrapper
                .extend(["ionice".to_owned(), "-c2".to_owned(), "-n0".to_owned()]);
        } else {
            plan.notes
                .push("IO priority: not available, ionice is not installed".to_owned());
        }
    }
}
