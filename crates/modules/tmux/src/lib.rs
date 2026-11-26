//! `DuskTerm` tmux module: lists, attaches and creates tmux sessions on this machine and on the
//! focused SSH tab's host. This crate only builds tmux command lines and reads `tmux ls`; the
//! app runs them off the UI thread. Control mode ([`control`], [`layout`]) shows a session's
//! windows as tabs and its panes as splits.
//!
//! Session names come from `tmux ls`, so they are untrusted text: [`shell_command`] quotes them
//! for a remote shell, a local tmux gets them as plain arguments with no shell between, and
//! [`display_name`] escapes them for the screen.

pub mod control;
pub mod layout;

use std::ffi::OsStr;
use std::path::{Path, PathBuf};

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

pub const ID: &str = "tmux";
/// Lists the sessions of this machine and of the focused SSH tab's host to attach one.
pub const ATTACH: &str = "tmux.attach";
/// Asks a name and creates a session: on the focused SSH tab's host, else on this machine.
pub const NEW: &str = "tmux.new";

/// Lists the sessions like [`ATTACH`], then shows the chosen one in control mode: its windows
/// as tabs, its panes as splits.
pub const CONTROL: &str = "tmux.control";

/// Why tmux text could not be read.
#[derive(Debug, thiserror::Error)]
pub enum TmuxError {
    #[error("not a tmux layout")]
    Layout,
    #[error("the tmux layout checksum does not match")]
    Checksum,
}

/// `tmux` arguments whose output [`parse_ls`] reads.
pub const LIST_ARGS: [&str; 3] = [
    "ls",
    "-F",
    "#{session_name}\t#{session_windows}\t#{session_attached}",
];

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "tmux",
    description: "Attach and create tmux sessions, on this machine or over SSH",
    depends_on: &[],
    activation: &[
        Activation::OnCommand(ATTACH),
        Activation::OnCommand(NEW),
        Activation::OnCommand(CONTROL),
    ],
    commands: &[
        CommandDecl {
            id: ATTACH,
            title: "tmux: Attach session",
        },
        CommandDecl {
            id: NEW,
            title: "tmux: New session",
        },
        CommandDecl {
            id: CONTROL,
            title: "tmux: Attach in control mode",
        },
    ],
    default_enabled: false,
    estimated_kib: 8,
};

pub static MODULE: Tmux = Tmux;

/// The module: the app runs tmux and opens the tabs.
pub struct Tmux;

struct Active;

impl Module for Tmux {
    fn manifest(&self) -> &ModuleManifest {
        &MANIFEST
    }

    fn activate(&self, _: &mut ModuleContext) -> Result<Box<dyn ActiveModule>, String> {
        Ok(Box::new(Active))
    }
}

impl ActiveModule for Active {
    fn run_command(&mut self, _: &str, _: &mut ModuleContext) -> Result<CommandOutcome, String> {
        Ok(CommandOutcome::None)
    }
}

/// A tmux session, from `tmux ls` with [`LIST_ARGS`].
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Session {
    pub name: String,
    pub windows: u32,
    /// Some client is attached to it.
    pub attached: bool,
}

/// Reads `tmux ls` with [`LIST_ARGS`]. Lines that are not sessions, such as "no server running
/// on …" or "error connecting to …" when no server runs, are skipped. The two counts are read
/// from the end of the line, so a name holding a tab is kept whole.
#[must_use]
pub fn parse_ls(output: &str) -> Vec<Session> {
    output
        .lines()
        .filter_map(|line| {
            let mut fields = line.trim_end_matches('\r').rsplitn(3, '\t');
            let attached = fields.next()?.trim().parse::<u32>().ok()?;
            let windows = fields.next()?.trim().parse::<u32>().ok()?;
            let name = fields.next().filter(|name| !name.is_empty())?;
            Some(Session {
                name: name.to_owned(),
                windows,
                attached: attached > 0,
            })
        })
        .collect()
}

/// `tmux` arguments that attach to the session named exactly `name` (`=`: no prefix or pattern
/// match).
#[must_use]
pub fn attach_args(name: &str) -> Vec<String> {
    vec!["attach".to_owned(), "-t".to_owned(), format!("={name}")]
}

/// `tmux` arguments that create the session `name` and attach to it, or attach to it when it
/// already exists (`-A`), so running them again after a dropped connection re-attaches. Without
/// a name tmux numbers a new session each time: the app names sessions with [`generated_name`].
#[must_use]
pub fn new_args(name: Option<&str>) -> Vec<String> {
    let mut args = vec!["new".to_owned()];
    if let Some(name) = name {
        args.push("-A".to_owned());
        args.push("-s".to_owned());
        args.push(name.to_owned());
    }
    args
}

/// `tmux` arguments that attach `name` in control mode (`-CC`: no echo, the stream wrapped in a
/// DCS so the pane that runs it can tell where control mode starts). `create`: make the session
/// when it does not exist (`new -A`), so a reconnect finds it again.
#[must_use]
pub fn control_args(name: &str, create: bool) -> Vec<String> {
    let mut args = vec!["-CC".to_owned()];
    if create {
        args.extend(new_args(Some(name)));
    } else {
        args.extend(attach_args(name));
    }
    args
}

/// A session name for "New session" left empty: `dt-` and a short hex id from `seed` (such as
/// the clock), a plain shell word.
#[must_use]
pub fn generated_name(seed: u64) -> String {
    // A 64-bit mix, so near seeds give unrelated names.
    let mut x = seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^= x >> 31;
    format!("dt-{:06x}", x & 0xff_ffff)
}

/// The command line that runs `tmux` with `args` in a remote POSIX shell. Every argument that is
/// not a plain word is single-quoted, so a session name is always one literal argument.
#[must_use]
pub fn shell_command(args: &[String]) -> String {
    let mut line = String::from("tmux");
    for arg in args {
        line.push(' ');
        line.push_str(&dt_module_api::shell::quote(arg));
    }
    line
}

/// [`shell_command`] of [`LIST_ARGS`], for an SSH exec channel.
#[must_use]
pub fn list_command() -> String {
    let args: Vec<String> = LIST_ARGS.iter().map(|arg| (*arg).to_owned()).collect();
    shell_command(&args)
}

/// Printed by [`host_list_command`] when the host has no `tmux`.
pub const NO_TMUX: &str = "@@dt-no-tmux@@";

/// [`list_command`] for an SSH host, run by `sh` whatever the login shell is: it prints
/// [`NO_TMUX`] when `tmux` is not on the host's `PATH`. Read with [`parse_host_ls`].
#[must_use]
pub fn host_list_command() -> String {
    let script = format!(
        "command -v tmux >/dev/null 2>&1 || {{ echo {NO_TMUX}; exit 0; }}; exec {}",
        list_command()
    );
    format!("exec sh -c {}", dt_module_api::shell::quote_always(&script))
}

/// Reads [`host_list_command`]'s output: `None` when the host has no tmux.
#[must_use]
pub fn parse_host_ls(output: &str) -> Option<Vec<Session>> {
    if output.lines().any(|line| line.trim() == NO_TMUX) {
        return None;
    }
    Some(parse_ls(output))
}

/// A session name for the screen: control characters and the Unicode marks that reorder or hide
/// text are written as `\u{…}` escapes, so a name cannot move the cursor, change colors or pose
/// as another name.
#[must_use]
pub fn display_name(name: &str) -> String {
    let mut shown = String::with_capacity(name.len());
    for c in name.chars() {
        let hidden = c.is_control()
            || matches!(
                c,
                '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{2066}'..='\u{2069}' | '\u{feff}'
            );
        if hidden {
            shown.extend(c.escape_unicode());
        } else {
            shown.push(c);
        }
    }
    shown
}

/// The `tmux` executable on `path` (the `PATH` value), found without starting a shell.
#[must_use]
pub fn find_tmux(path: &OsStr) -> Option<PathBuf> {
    let names: &[&str] = if cfg!(windows) {
        &["tmux.exe", "tmux"]
    } else {
        &["tmux"]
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
    fn ls_output_becomes_sessions() {
        let output = "work\t3\t1\nscratch pad\t1\t0\n";
        assert_eq!(
            parse_ls(output),
            vec![
                Session {
                    name: "work".to_owned(),
                    windows: 3,
                    attached: true,
                },
                Session {
                    name: "scratch pad".to_owned(),
                    windows: 1,
                    attached: false,
                },
            ]
        );
        assert_eq!(
            parse_ls("no server running on /tmp/tmux-1000/default\n"),
            []
        );
    }

    #[test]
    fn names_are_quoted() {
        // `=` asks tmux for the exact session, never a prefix or pattern match.
        assert_eq!(
            shell_command(&attach_args("a b'c")),
            r"tmux attach -t '=a b'\''c'"
        );
        assert_eq!(
            shell_command(&attach_args("$(reboot)")),
            "tmux attach -t '=$(reboot)'"
        );
        assert_eq!(
            shell_command(&attach_args("work")),
            "tmux attach -t '=work'"
        );
        // A named session is attached when it exists, so running it again re-attaches.
        assert_eq!(
            shell_command(&new_args(Some("work"))),
            "tmux new -A -s work"
        );
        assert_eq!(new_args(None), ["new"]);
        assert_eq!(
            list_command(),
            "tmux ls -F '#{session_name}\t#{session_windows}\t#{session_attached}'"
        );
    }

    #[test]
    fn control_mode_attaches_exactly() {
        assert_eq!(
            shell_command(&control_args("far x", false)),
            "tmux -CC attach -t '=far x'"
        );
        assert_eq!(
            shell_command(&control_args("work", true)),
            "tmux -CC new -A -s work"
        );
    }

    #[test]
    fn host_list_tells_a_missing_tmux() {
        let command = host_list_command();
        assert!(command.starts_with("exec sh -c '"), "{command}");
        assert!(command.contains(NO_TMUX), "{command}");
        assert_eq!(parse_host_ls(&format!("{NO_TMUX}\n")), None);
        assert_eq!(parse_host_ls("work\t1\t0\n").map(|s| s.len()), Some(1));
        assert_eq!(parse_host_ls(""), Some(Vec::new()));
    }

    #[test]
    fn generated_names_are_plain_and_differ() {
        let (a, b) = (generated_name(1), generated_name(2));
        assert!(a.starts_with("dt-"), "{a}");
        assert_ne!(a, b);
        assert_eq!(dt_module_api::shell::quote(&a), a);
    }

    #[test]
    fn odd_ls_lines_are_skipped_and_tabs_kept() {
        let sessions = parse_ls("a\tb\t2\t0\r\nbad\tx\t1\n\t1\t0\nerror connecting to /tmp/x\n");
        assert_eq!(sessions.len(), 1);
        assert_eq!(sessions[0].name, "a\tb");
        assert_eq!(sessions[0].windows, 2);
    }

    #[test]
    fn names_are_shown_without_control_characters() {
        assert_eq!(display_name("work"), "work");
        assert_eq!(display_name("a\x1b[31mb"), "a\\u{1b}[31mb");
        assert_eq!(display_name("x\u{202e}y\n"), "x\\u{202e}y\\u{a}");
        assert_eq!(display_name("café"), "café");
    }

    #[cfg(unix)]
    #[test]
    fn tmux_is_found_on_path_without_a_shell() {
        use std::os::unix::fs::PermissionsExt as _;
        let root = std::env::temp_dir().join(format!("dt-tmux-path-{}", std::process::id()));
        let (empty, with) = (root.join("empty"), root.join("bin"));
        std::fs::create_dir_all(&empty).unwrap();
        std::fs::create_dir_all(&with).unwrap();
        let tmux = with.join("tmux");
        std::fs::write(&tmux, "#!/bin/sh\n").unwrap();
        std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o644)).unwrap();
        let path = std::env::join_paths([&empty, &with]).unwrap();
        assert_eq!(find_tmux(&path), None, "a file that cannot run is not tmux");
        std::fs::set_permissions(&tmux, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(find_tmux(&path), Some(tmux));
        assert_eq!(find_tmux(OsStr::new("")), None);
        std::fs::remove_dir_all(&root).unwrap();
    }
}
