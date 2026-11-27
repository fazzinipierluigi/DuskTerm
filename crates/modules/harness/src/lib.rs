//! `DuskTerm` AI harnesses module: finds Claude Code, Codex, `OpenCode`, Gemini CLI, pi and
//! `DeepSeek` Harness on `PATH`, reads their versions, offers their official install and update
//! commands, launches them in a tab and registers `duskterm mcp` with them.
//!
//! The commands come only from [`catalog`], verified against each harness's official docs.
//! Detection looks at files on `PATH` and starts no process; the app reads versions off the UI
//! thread, and runs an install, update or connect command only after the user confirms the
//! exact command line.
//!
//! Hooks: [`decode`] reads the payloads each harness documents (Claude Code hooks and status
//! line, Codex `notify`, `OpenCode` plugin events, Gemini CLI hooks), which
//! `duskterm harness-event` forwards to the running app; [`hook_setup`] gives the config text
//! that runs it. [`launch_plan`] plans an accelerated launch.

mod accel;
mod catalog;
mod events;

pub use accel::{Accel, Host, LaunchPlan, Priority, launch_plan, launch_plan_on};
pub use catalog::{Entry, McpHook, catalog, connect, entry};
pub use events::{
    HarnessError, HarnessEvent, HookSetup, MAX_PAYLOAD, clean, decode, has_hooks, hook_setup,
};

use std::ffi::OsStr;
use std::fmt;
use std::path::{Path, PathBuf};

use dt_module_api::{
    Activation, ActiveModule, CommandDecl, CommandOutcome, Module, ModuleContext, ModuleManifest,
};

/// The module id.
pub const ID: &str = "harness";

/// Lists the harnesses with their versions and actions.
pub const MANAGE: &str = "harness.manage";

/// Lists this run's harness events and notices.
pub const EVENTS: &str = "harness.events";

/// What the app shows for a command or feature the docs do not document.
pub const NOT_AVAILABLE: &str = "not available";

static MANIFEST: ModuleManifest = ModuleManifest {
    id: ID,
    name: "AI harnesses",
    description: "Find, install, launch and connect AI coding harnesses",
    depends_on: &[],
    activation: &[Activation::OnCommand(MANAGE), Activation::OnCommand(EVENTS)],
    commands: &[
        CommandDecl {
            id: MANAGE,
            title: "AI harnesses: Manage",
        },
        CommandDecl {
            id: EVENTS,
            title: "AI harnesses: Session events",
        },
    ],
    default_enabled: false,
    estimated_kib: 8,
};

pub static MODULE: Harnesses = Harnesses;

pub struct Harnesses;

struct Active;

impl Module for Harnesses {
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

/// An AI coding harness.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Harness {
    ClaudeCode,
    Codex,
    OpenCode,
    Gemini,
    /// pi coding agent (`earendil-works/pi`, formerly `badlogic/pi-mono`).
    Pi,
    /// `DeepSeek` Harness (`dsh`).
    DeepSeek,
}

/// Every harness, in the order lists show them.
pub const ALL: [Harness; 6] = [
    Harness::ClaudeCode,
    Harness::Codex,
    Harness::OpenCode,
    Harness::Gemini,
    Harness::Pi,
    Harness::DeepSeek,
];

impl Harness {
    /// A stable id for palette and selector rows.
    #[must_use]
    pub const fn id(self) -> &'static str {
        match self {
            Self::ClaudeCode => "claude-code",
            Self::Codex => "codex",
            Self::OpenCode => "opencode",
            Self::Gemini => "gemini",
            Self::Pi => "pi",
            Self::DeepSeek => "deepseek",
        }
    }

    #[must_use]
    pub fn from_id(id: &str) -> Option<Self> {
        ALL.into_iter().find(|harness| harness.id() == id)
    }

    /// The product name, as its docs write it.
    #[must_use]
    pub const fn name(self) -> &'static str {
        match self {
            Self::ClaudeCode => "Claude Code",
            Self::Codex => "Codex",
            Self::OpenCode => "OpenCode",
            Self::Gemini => "Gemini CLI",
            Self::Pi => "pi",
            Self::DeepSeek => "DeepSeek Harness",
        }
    }
}

/// The operating systems a command is documented for.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum OsFamily {
    Linux,
    MacOs,
    Windows,
    /// Linux and macOS.
    Unix,
    /// Every system.
    Any,
}

impl OsFamily {
    /// The system this build runs on.
    #[must_use]
    pub const fn current() -> Self {
        if cfg!(windows) {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }

    /// Whether a command documented for `self` runs on `os`.
    #[must_use]
    pub const fn covers(self, os: Self) -> bool {
        match self {
            Self::Any => true,
            Self::Unix => matches!(os, Self::Linux | Self::MacOs | Self::Unix),
            Self::Linux => matches!(os, Self::Linux),
            Self::MacOs => matches!(os, Self::MacOs),
            Self::Windows => matches!(os, Self::Windows),
        }
    }
}

/// An official install or update command.
#[derive(Debug, Eq, PartialEq)]
pub struct InstallCmd {
    pub os: OsFamily,
    pub argv: &'static [&'static str],
}

/// The install or update commands for one system, or none documented.
#[derive(Debug, Eq, PartialEq)]
pub enum Offer {
    Commands(Vec<&'static InstallCmd>),
    NotAvailable,
}

impl fmt::Display for Offer {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NotAvailable => f.write_str(NOT_AVAILABLE),
            Self::Commands(commands) => {
                let lines: Vec<String> = commands
                    .iter()
                    .map(|command| command_line(command.argv))
                    .collect();
                f.write_str(&lines.join("\n"))
            }
        }
    }
}

fn offer(commands: &'static [InstallCmd], os: OsFamily) -> Offer {
    let found: Vec<_> = commands
        .iter()
        .filter(|command| command.os.covers(os))
        .collect();
    if found.is_empty() {
        Offer::NotAvailable
    } else {
        Offer::Commands(found)
    }
}

/// The documented install commands of `harness` on `os`.
#[must_use]
pub fn install_offer(harness: Harness, os: OsFamily) -> Offer {
    offer(entry(harness).install, os)
}

/// The documented update commands of `harness` on `os`.
#[must_use]
pub fn update_offer(harness: Harness, os: OsFamily) -> Offer {
    offer(entry(harness).update, os)
}

/// The arguments that start `harness`'s terminal app, or `None` when not documented.
#[must_use]
pub fn launch_args(harness: Harness) -> Option<&'static [&'static str]> {
    entry(harness).launch
}

/// How to register `duskterm mcp` with a harness.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum Connect {
    /// A command to run.
    Command(Vec<String>),
    /// Text to paste into the harness's config file.
    Snippet { file_hint: String, text: String },
    /// Not documented: "not available".
    Unsupported,
}

/// An argument list as one line to show, each argument quoted for a POSIX shell when needed.
#[must_use]
pub fn command_line<S: AsRef<str>>(argv: &[S]) -> String {
    argv.iter()
        .map(|arg| dt_module_api::shell::quote(arg.as_ref()).into_owned())
        .collect::<Vec<_>>()
        .join(" ")
}

/// The harnesses found on `path_var` with their binaries, in [`ALL`] order, the first match on
/// `PATH` for each, found as [`find_program`] finds them. Starts no process.
#[must_use]
pub fn detect(path_var: &OsStr, pathext: Option<&OsStr>) -> Vec<(Harness, PathBuf)> {
    let extensions = pathext.map(extensions);
    let dirs: Vec<PathBuf> = std::env::split_paths(path_var)
        .filter(|dir| !dir.as_os_str().is_empty())
        .collect();
    ALL.into_iter()
        .filter_map(|harness| {
            let binary = entry(harness).binary;
            dirs.iter()
                .find_map(|dir| find_in(dir, binary, extensions.as_deref()))
                .map(|found| (harness, found))
        })
        .collect()
}

/// `PATHEXT` as Windows uses it when it starts a bare program name. An unset `PATHEXT` is
/// `None` elsewhere and its default list on Windows.
#[must_use]
pub fn pathext_from_env() -> Option<std::ffi::OsString> {
    cfg!(windows)
        .then(|| std::env::var_os("PATHEXT").unwrap_or_else(|| ".COM;.EXE;.BAT;.CMD".into()))
}

/// `program` on `path_var`, the first directory that has it: with `pathext` (Windows
/// `PATHEXT`), the name as given when it already ends in one of the extensions, else the name
/// plus each extension in order, matched without case; without it, an executable file of that
/// exact name. Starts no process.
#[must_use]
pub fn find_program(path_var: &OsStr, pathext: Option<&OsStr>, program: &str) -> Option<PathBuf> {
    let extensions = pathext.map(extensions);
    std::env::split_paths(path_var)
        .filter(|dir| !dir.as_os_str().is_empty())
        .find_map(|dir| find_in(&dir, program, extensions.as_deref()))
}

/// The entries of a `PATHEXT` value: trimmed, each a `.` and at least one character.
fn extensions(value: &OsStr) -> Vec<String> {
    value
        .to_string_lossy()
        .split(';')
        .map(str::trim)
        .filter(|ext| ext.starts_with('.') && ext.len() > 1)
        .map(str::to_owned)
        .collect()
}

fn find_in(dir: &Path, binary: &str, extensions: Option<&[String]>) -> Option<PathBuf> {
    match extensions {
        Some(extensions) => {
            let lower = binary.to_ascii_lowercase();
            let named = extensions
                .iter()
                .any(|ext| lower.ends_with(&ext.to_ascii_lowercase()))
                .then(|| dir.join(binary))
                .filter(|candidate| candidate.is_file());
            // The lower case spelling first: it is how the files are named on disk, and on a
            // file system that ignores case (Windows) it is the spelling the path keeps.
            named.or_else(|| {
                extensions.iter().find_map(|ext| {
                    [
                        format!("{binary}{}", ext.to_ascii_lowercase()),
                        format!("{binary}{ext}"),
                    ]
                    .into_iter()
                    .map(|name| dir.join(name))
                    .find(|candidate| candidate.is_file())
                })
            })
        }
        None => Some(dir.join(binary)).filter(|candidate| is_executable(candidate)),
    }
}

#[cfg(unix)]
fn is_executable(path: &Path) -> bool {
    use std::os::unix::fs::PermissionsExt as _;
    std::fs::metadata(path)
        .is_ok_and(|meta| meta.is_file() && meta.permissions().mode() & 0o111 != 0)
}

#[cfg(not(unix))]
fn is_executable(path: &Path) -> bool {
    path.is_file()
}

/// The version in `<binary> <version_args>` output: the first word that reads as a dotted
/// version (`2.1.211`, `v2.0.21`, `0.2.3-alpha.2`), without a leading `v`. Every harness prints
/// one such word (Claude Code `2.1.211 (Claude Code)`, Codex `codex-cli 0.143.0`, the others the
/// bare version), so one reader serves them all.
#[must_use]
pub fn parse_version(_harness: Harness, output: &str) -> Option<String> {
    output
        .split(|c: char| c.is_whitespace() || matches!(c, '(' | ')' | ',' | ';'))
        .map(|word| word.strip_prefix('v').unwrap_or(word))
        .find(|word| is_version(word))
        .map(str::to_owned)
}

fn is_version(word: &str) -> bool {
    let core_end = word.find(['-', '+']).unwrap_or(word.len());
    let (core, rest) = word.split_at(core_end);
    let parts: Vec<&str> = core.split('.').collect();
    parts.len() >= 2
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
        && rest
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b'+'))
}
