//! Container and virtual machine runtimes, driven through their CLIs only: Docker and Podman
//! (`ps`, `exec -it`), Incus and LXD's `lxc` (`list`, `exec`), libvirt (`virsh list`,
//! `virsh console`) and Proxmox (`pct list`/`pct enter`, `qm list`/`qm terminal`).
//!
//! Lists are read here; the app runs the commands, locally from `PATH` or on an SSH host with
//! [`host_list_command`], which finds and lists every runtime in one exec.

use std::ffi::OsStr;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use crate::{PS_ARGS, exec_args, parse_ps};

/// A runtime whose CLI lists and opens guests.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Runtime {
    Docker,
    Podman,
    Incus,
    /// LXD's `lxc` client, which shares Incus's commands.
    Lxc,
    /// libvirt's `virsh`.
    Virsh,
    /// Proxmox containers (`pct`).
    ProxmoxCt,
    /// Proxmox virtual machines (`qm`).
    ProxmoxVm,
}

/// Every runtime, in the order lists show them.
pub const ALL: [Runtime; 7] = [
    Runtime::Docker,
    Runtime::Podman,
    Runtime::Incus,
    Runtime::Lxc,
    Runtime::Virsh,
    Runtime::ProxmoxCt,
    Runtime::ProxmoxVm,
];

impl Runtime {
    /// The runtime whose CLI is `binary`.
    #[must_use]
    pub fn from_binary(name: &str) -> Option<Self> {
        ALL.into_iter().find(|runtime| binary(*runtime) == name)
    }

    /// The name lists show.
    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Docker => "Docker",
            Self::Podman => "Podman",
            Self::Incus => "Incus",
            Self::Lxc => "LXD",
            Self::Virsh => "libvirt",
            Self::ProxmoxCt => "Proxmox CT",
            Self::ProxmoxVm => "Proxmox VM",
        }
    }
}

/// The runtime's CLI.
#[must_use]
pub const fn binary(runtime: Runtime) -> &'static str {
    match runtime {
        Runtime::Docker => "docker",
        Runtime::Podman => "podman",
        Runtime::Incus => "incus",
        Runtime::Lxc => "lxc",
        Runtime::Virsh => "virsh",
        Runtime::ProxmoxCt => "pct",
        Runtime::ProxmoxVm => "qm",
    }
}

fn owned(args: &[&str]) -> Vec<String> {
    args.iter().map(|arg| (*arg).to_owned()).collect()
}

/// Arguments that list the runtime's guests in the form [`parse_list`] reads.
#[must_use]
pub fn list_args(runtime: Runtime) -> Vec<String> {
    match runtime {
        Runtime::Docker | Runtime::Podman => owned(&PS_ARGS),
        Runtime::Incus | Runtime::Lxc => owned(&["list", "--format", "csv", "-c", "ns"]),
        Runtime::Virsh => owned(&["list", "--name"]),
        Runtime::ProxmoxCt | Runtime::ProxmoxVm => owned(&["list"]),
    }
}

/// A running container or virtual machine.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Guest {
    pub runtime: Runtime,
    /// What the open command names: the container id, or the name or VMID.
    pub id: String,
    pub name: String,
    /// The image, or the VMID; empty when the name says it all.
    pub detail: String,
}

/// A word that can stand as one command argument and be shown: no option look-alike, no
/// control or invisible characters.
fn plain(word: &str) -> bool {
    !word.is_empty()
        && !word.starts_with('-')
        && !word.chars().any(|c| {
            c.is_control()
                || matches!(
                    c,
                    '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
                )
        })
}

fn named(runtime: Runtime, id: &str, name: &str, detail: &str) -> Option<Guest> {
    (plain(id) && plain(name)).then(|| Guest {
        runtime,
        id: id.to_owned(),
        name: name.to_owned(),
        detail: detail.to_owned(),
    })
}

/// Reads the output of [`list_args`]: only running guests; headers and malformed lines are
/// skipped.
#[must_use]
pub fn parse_list(runtime: Runtime, output: &str) -> Vec<Guest> {
    match runtime {
        Runtime::Docker | Runtime::Podman => parse_ps(output)
            .into_iter()
            .filter_map(|container| {
                named(runtime, &container.id, &container.name, &container.image)
            })
            .collect(),
        Runtime::Incus | Runtime::Lxc => output
            .lines()
            .filter_map(|line| {
                let (name, state) = line.trim().rsplit_once(',')?;
                let name = name.trim().trim_matches('"');
                (state.trim().trim_matches('"') == "RUNNING")
                    .then(|| named(runtime, name, name, ""))?
            })
            .collect(),
        Runtime::Virsh => output
            .lines()
            .map(str::trim)
            .filter_map(|name| named(runtime, name, name, ""))
            .collect(),
        // `VMID Status [Lock] Name`: the lock column is empty when unlocked.
        Runtime::ProxmoxCt => output
            .lines()
            .filter_map(|line| {
                let words: Vec<&str> = line.split_whitespace().collect();
                let (id, status, name) = (words.first()?, words.get(1)?, words.last()?);
                let valid = words.len() >= 3
                    && *status == "running"
                    && id.chars().all(|c| c.is_ascii_digit());
                valid.then(|| named(runtime, id, name, id))?
            })
            .collect(),
        // `VMID NAME STATUS MEM(MB) BOOTDISK(GB) PID`.
        Runtime::ProxmoxVm => output
            .lines()
            .filter_map(|line| {
                let mut words = line.split_whitespace();
                let (id, name, status) = (words.next()?, words.next()?, words.next()?);
                let valid = status == "running" && id.chars().all(|c| c.is_ascii_digit());
                valid.then(|| named(runtime, id, name, id))?
            })
            .collect(),
    }
}

/// Arguments for the runtime's CLI that open a terminal in `guest`.
#[must_use]
pub fn open_args(guest: &Guest) -> Vec<String> {
    match guest.runtime {
        Runtime::Docker | Runtime::Podman => exec_args(&guest.id),
        Runtime::Incus | Runtime::Lxc => owned(&["exec", &guest.id, "--", "sh"]),
        Runtime::Virsh => owned(&["console", &guest.id]),
        Runtime::ProxmoxCt => owned(&["enter", &guest.id]),
        Runtime::ProxmoxVm => owned(&["terminal", &guest.id]),
    }
}

/// `binary` followed by `args`, each quoted for a remote POSIX shell.
fn command_line(binary: &str, args: &[String]) -> String {
    let mut line = binary.to_owned();
    for arg in args {
        line.push(' ');
        line.push_str(&dt_module_api::shell::quote(arg));
    }
    line
}

/// The command line that opens `guest` in a remote POSIX shell, for an SSH tab's command.
#[must_use]
pub fn shell_command(guest: &Guest) -> String {
    command_line(binary(guest.runtime), &open_args(guest))
}

/// What one runtime answered.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Listing {
    Guests(Vec<Guest>),
    /// The command failed (no permission, daemon down): its first error line.
    Failed(String),
}

/// Error text longer than this is cut.
const ERROR_LIMIT: usize = 200;

/// The first non-empty line of `text`, control characters made spaces and the length bounded,
/// so a runtime's error can be shown as is.
fn error_line(text: &str) -> String {
    let line = text
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty())
        .unwrap_or("the command failed");
    line.chars()
        .map(|c| if c.is_control() { ' ' } else { c })
        .take(ERROR_LIMIT)
        .collect()
}

/// What a local run of [`list_args`] answered.
#[must_use]
pub fn listing(runtime: Runtime, success: bool, stdout: &[u8], stderr: &[u8]) -> Listing {
    if success {
        Listing::Guests(parse_list(runtime, &String::from_utf8_lossy(stdout)))
    } else {
        Listing::Failed(error_line(&String::from_utf8_lossy(stderr)))
    }
}

/// Starts a runtime's part of [`host_list_command`]'s output.
const START: &str = "@@dt-rt ";
/// Ends it: the exit status and the first error line.
const END: &str = "@@dt-rt-end ";

/// One SSH exec that lists every runtime the host has: each found with `command -v` is run
/// with its stdout between [`START`] and [`END`] marks and its first stderr line after the end
/// mark. Wrapped in `sh -c`, so a login shell that is not POSIX (fish) runs it too.
#[must_use]
pub fn host_list_command() -> String {
    let mut script = String::new();
    for runtime in ALL {
        let name = binary(runtime);
        let _ = write!(
            script,
            "if command -v {name} >/dev/null 2>&1; then echo '{START}{name}'; \
             {{ e=$({line} 2>&1 >&3); s=$?; }} 3>&1; \
             printf '{END}%s %s\\n' \"$s\" \"$(printf '%s\\n' \"$e\" | sed -n '/./{{p;q;}}')\"; fi; ",
            line = command_line(name, &list_args(runtime)),
        );
    }
    format!("exec sh -c {}", dt_module_api::shell::quote_always(&script))
}

/// Reads [`host_list_command`]'s output: one entry per runtime the host has, in order. A part
/// without its end mark (the answer was cut) is dropped.
#[must_use]
pub fn parse_host_lists(output: &str) -> Vec<(Runtime, Listing)> {
    let mut lists = Vec::new();
    let mut open: Option<(Runtime, String)> = None;
    for line in output.lines() {
        if let Some(name) = line.strip_prefix(START) {
            open = Runtime::from_binary(name.trim()).map(|runtime| (runtime, String::new()));
        } else if let Some(rest) = line.strip_prefix(END) {
            let Some((runtime, body)) = open.take() else {
                continue;
            };
            let (status, error) = rest.split_once(' ').unwrap_or((rest, ""));
            let listing = if status.trim() == "0" {
                Listing::Guests(parse_list(runtime, &body))
            } else {
                Listing::Failed(error_line(error))
            };
            lists.push((runtime, listing));
        } else if let Some((_, body)) = &mut open {
            body.push_str(line);
            body.push('\n');
        }
    }
    lists
}

/// The runtime's CLI on `path` (a `PATH` value), without starting a shell.
#[must_use]
pub fn find_binary(path: &OsStr, runtime: Runtime) -> Option<PathBuf> {
    let name = binary(runtime);
    let names = if cfg!(windows) {
        vec![format!("{name}.exe"), name.to_owned()]
    } else {
        vec![name.to_owned()]
    };
    std::env::split_paths(path)
        .filter(|dir| !dir.as_os_str().is_empty())
        .flat_map(|dir| names.iter().map(move |name| dir.join(name)))
        .find(|candidate| is_executable(candidate))
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path).is_ok_and(|meta| meta.is_file())
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn error_lines_are_bounded() {
        assert_eq!(error_line(&"x".repeat(1000)).len(), ERROR_LIMIT);
    }

    #[cfg(unix)]
    #[test]
    fn host_command_runs_in_sh() {
        // Fake runtimes on PATH: pct lists, qm fails, the rest are missing.
        let dir = std::env::temp_dir().join(format!("dt-rt-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let write = |name: &str, body: &str| {
            use std::os::unix::fs::PermissionsExt as _;
            let path = dir.join(name);
            std::fs::write(&path, body).unwrap();
            std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o755)).unwrap();
        };
        write(
            "pct",
            "#!/bin/sh\necho 'VMID Status Lock Name'\necho '101 running  db'\necho warn >&2\n",
        );
        write(
            "qm",
            "#!/bin/sh\necho 'qm: permission denied' >&2\nexit 2\n",
        );
        let command = host_list_command();
        let script = command.strip_prefix("exec sh -c ").unwrap();
        // Only the fakes and the tools the script needs, so no real runtime of this machine runs.
        for tool in ["sh", "sed"] {
            let real = ["/usr/bin", "/bin"]
                .iter()
                .map(|bin| Path::new(bin).join(tool))
                .find(|path| path.exists())
                .unwrap();
            std::os::unix::fs::symlink(real, dir.join(tool)).unwrap();
        }
        let output = std::process::Command::new("/bin/sh")
            .arg("-c")
            .arg(format!("exec sh -c {script}"))
            .env("PATH", &dir)
            .output()
            .unwrap();
        let _ = std::fs::remove_dir_all(&dir);
        let lists = parse_host_lists(&String::from_utf8_lossy(&output.stdout));
        let found: Vec<Runtime> = lists.iter().map(|(runtime, _)| *runtime).collect();
        assert!(found.contains(&Runtime::ProxmoxCt), "{lists:?}");
        let pct = lists
            .iter()
            .find(|(r, _)| *r == Runtime::ProxmoxCt)
            .unwrap();
        assert!(matches!(&pct.1, Listing::Guests(g) if g.len() == 1 && g[0].name == "db"));
        let qm = lists
            .iter()
            .find(|(r, _)| *r == Runtime::ProxmoxVm)
            .unwrap();
        assert_eq!(qm.1, Listing::Failed("qm: permission denied".to_owned()));
    }
}
