//! Launch acceleration: the wrapper, environment and notes a profile's settings give.
#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use std::path::Path;

use dt_mod_harness::{Accel, Host, LaunchPlan, OsFamily, Priority, launch_plan, launch_plan_on};

fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

fn env<'a>(plan: &'a LaunchPlan, key: &str) -> Option<&'a str> {
    plan.env
        .iter()
        .find(|(name, _)| name == key)
        .map(|(_, value)| value.as_str())
}

const LINUX_HOST: Host = Host {
    ram_dir: None,
    systemd_run: true,
    nice: true,
    ionice: true,
};

#[test]
#[cfg_attr(
    windows,
    ignore = "the Linux plan's folders are joined with the host's path separator"
)]
fn launch_plan_linux() {
    let accel = Accel {
        cpu_priority: Priority::High,
        io_priority: true,
        memory_limit_mib: Some(2048),
        cache_env: true,
    };
    let host = Host {
        ram_dir: Some("/run/user/1000".into()),
        ..LINUX_HOST
    };
    let plan = launch_plan_on(
        &accel,
        OsFamily::Linux,
        Path::new("/home/u/.cache/duskterm"),
        &host,
    );
    assert_eq!(
        plan.wrapper,
        strings(&[
            "systemd-run",
            "--user",
            "--scope",
            "-p",
            "MemoryMax=2048M",
            "--quiet",
            "nice",
            "-n",
            "-5",
            "ionice",
            "-c2",
            "-n0",
        ])
    );
    assert!(plan.wrapper.starts_with(&strings(&[
        "systemd-run",
        "--user",
        "--scope",
        "-p",
        "MemoryMax=2048M",
    ])));
    assert_eq!(
        env(&plan, "NODE_COMPILE_CACHE"),
        Some("/home/u/.cache/duskterm/harness/node-compile-cache")
    );
    assert_eq!(
        env(&plan, "npm_config_cache"),
        Some("/home/u/.cache/duskterm/harness/npm")
    );
    assert_eq!(
        env(&plan, "PIP_CACHE_DIR"),
        Some("/home/u/.cache/duskterm/harness/pip")
    );
    assert_eq!(
        env(&plan, "TMPDIR"),
        Some("/run/user/1000/duskterm-harness-tmp")
    );
    // Above normal needs CAP_SYS_NICE: said, never escalated.
    assert!(plan.notes.iter().any(|note| note.contains("CAP_SYS_NICE")));
    assert!(
        !plan
            .wrapper
            .iter()
            .any(|arg| arg == "sudo" || arg == "pkexec")
    );
    assert_eq!(plan.priority, Priority::High);
    assert_eq!(plan.job_memory_mib, None);

    // AboveNormal is a smaller step; without systemd-run the memory cap is a note.
    let accel = Accel {
        cpu_priority: Priority::AboveNormal,
        io_priority: false,
        memory_limit_mib: Some(512),
        cache_env: false,
    };
    let host = Host {
        systemd_run: false,
        ..LINUX_HOST
    };
    let plan = launch_plan_on(&accel, OsFamily::Linux, Path::new("/c"), &host);
    assert_eq!(plan.wrapper, strings(&["nice", "-n", "-2"]));
    assert!(plan.env.is_empty());
    assert!(plan.notes.iter().any(|note| note.contains("systemd-run")));

    // Normal priority with only the IO class: no nice at all.
    let accel = Accel {
        io_priority: true,
        ..Accel::default()
    };
    let plan = launch_plan_on(&accel, OsFamily::Linux, Path::new("/c"), &LINUX_HOST);
    assert_eq!(plan.wrapper, strings(&["ionice", "-c2", "-n0"]));
    assert!(plan.notes.is_empty());
}

#[test]
fn launch_plan_windows() {
    let accel = Accel {
        cpu_priority: Priority::High,
        io_priority: true,
        memory_limit_mib: Some(2048),
        cache_env: true,
    };
    let host = Host {
        ram_dir: None,
        systemd_run: false,
        nice: false,
        ionice: false,
    };
    let plan = launch_plan_on(
        &accel,
        OsFamily::Windows,
        Path::new(r"C:\Users\u\AppData\Local\duskterm"),
        &host,
    );
    // No wrapper program: the spawn code sets the priority class and the Job Object.
    assert!(plan.wrapper.is_empty());
    assert_eq!(plan.priority, Priority::High);
    assert_eq!(plan.job_memory_mib, Some(2048));
    assert!(
        plan.notes
            .iter()
            .any(|note| note.contains("HIGH_PRIORITY_CLASS"))
    );
    assert!(
        plan.notes
            .iter()
            .any(|note| note.contains("Job Object") && note.contains("2048"))
    );
    assert!(plan.notes.iter().any(|note| note.contains("IO priority")));
    let cache = env(&plan, "NODE_COMPILE_CACHE").unwrap();
    assert!(
        cache.starts_with(r"C:\Users\u\AppData\Local\duskterm"),
        "{cache}"
    );
    assert!(cache.ends_with("node-compile-cache"), "{cache}");
    assert!(env(&plan, "npm_config_cache").is_some());
    assert!(env(&plan, "PIP_CACHE_DIR").is_some());
    // No RAM-backed folder on Windows: TEMP stays.
    assert_eq!(env(&plan, "TEMP"), None);
    assert_eq!(env(&plan, "TMPDIR"), None);
}

#[test]
fn accel_off_is_plain() {
    let accel = Accel::default();
    assert_eq!(accel.cpu_priority, Priority::Normal);
    assert!(!accel.io_priority && !accel.cache_env && accel.memory_limit_mib.is_none());
    assert!(!accel.is_on());
    for os in [OsFamily::Linux, OsFamily::Windows, OsFamily::MacOs] {
        let plan = launch_plan(&accel, os, Path::new("/c"));
        assert!(plan.wrapper.is_empty(), "{os:?}");
        assert!(plan.env.is_empty(), "{os:?}");
        assert!(plan.notes.is_empty(), "{os:?}");
        assert_eq!(plan.job_memory_mib, None);
    }
}
