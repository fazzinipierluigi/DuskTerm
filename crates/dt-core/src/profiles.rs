//! Local shell profiles.

use dt_config::{Config, ProfileConfig, SerialProfile, SshProfile, TelnetProfile};
use std::collections::HashSet;

const NOT_INTERACTIVE: [&str; 6] = [
    "nologin",
    "false",
    "git-shell",
    "rbash",
    "systemd-home-fallback-shell",
    "sync",
];

/// A profile ready to be started.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Profile {
    pub id: String,
    pub name: String,
    pub command: String,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<String>,
    pub color: Option<String>,
    pub icon: Option<String>,
    pub group: Option<String>,
    pub ssh: Option<SshProfile>,
    pub telnet: Option<TelnetProfile>,
    pub serial: Option<SerialProfile>,
    /// Detected automatically rather than defined by the user.
    pub builtin: bool,
    /// Keeps the profile name as tab title.
    pub disable_dynamic_title: bool,
    pub behavior_on_session_end: dt_config::SessionEnd,
    pub clear_on_connect: bool,
}

/// System facts used for detection, injectable for tests.
pub struct ShellProbe {
    pub etc_shells: String,
    pub default_shell: Option<String>,
    /// Further candidate paths, such as shells found on `PATH` or on Windows.
    pub extra: Vec<String>,
    pub exists: Box<dyn Fn(&str) -> bool>,
}

fn shell_name(path: &str) -> String {
    let name = path.rsplit(['/', '\\']).next().unwrap_or(path);
    name.strip_suffix(".exe").unwrap_or(name).to_owned()
}

/// Lists usable shells, the default one first and each name once.
#[must_use]
pub fn detect_shells(probe: &ShellProbe) -> Vec<Profile> {
    let listed = probe
        .etc_shells
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty() && !line.starts_with('#'));
    let candidates = probe
        .default_shell
        .iter()
        .map(String::as_str)
        .chain(listed)
        .chain(probe.extra.iter().map(String::as_str));
    let mut seen = HashSet::new();
    let mut shells = Vec::new();
    for path in candidates {
        let name = shell_name(path);
        if NOT_INTERACTIVE.contains(&name.as_str())
            || !(probe.exists)(path)
            || !seen.insert(name.clone())
        {
            continue;
        }
        shells.push(Profile {
            id: format!("local:{name}"),
            name,
            command: path.to_owned(),
            builtin: true,
            ..Profile::default()
        });
    }
    shells
}

fn from_config(profile: &ProfileConfig) -> Profile {
    Profile {
        id: profile.id.clone(),
        name: profile.name.clone(),
        command: profile.command.clone(),
        args: profile.args.clone(),
        env: profile
            .env
            .iter()
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        cwd: profile.cwd.clone(),
        color: profile.color.clone(),
        icon: profile.icon.clone(),
        group: profile.group.clone(),
        ssh: profile.ssh.clone(),
        telnet: profile.telnet.clone(),
        serial: profile.serial.clone(),
        builtin: false,
        disable_dynamic_title: profile.disable_dynamic_title,
        behavior_on_session_end: profile.behavior_on_session_end,
        clear_on_connect: profile.clear_on_connect,
    }
}

/// Merges detected shells with user profiles. A user profile replaces a detected one with the same id.
#[must_use]
pub fn all_profiles(config: &Config, detected: Vec<Profile>) -> Vec<Profile> {
    let user_ids: HashSet<&str> = config
        .profiles
        .iter()
        .map(|profile| profile.id.as_str())
        .collect();
    let mut profiles: Vec<Profile> = config.profiles.iter().map(from_config).collect();
    profiles.extend(
        detected
            .into_iter()
            .filter(|profile| !user_ids.contains(profile.id.as_str())),
    );
    profiles
}

/// Reads the real system.
#[must_use]
pub fn system_probe() -> ShellProbe {
    let path_var = std::env::var_os("PATH").unwrap_or_default();
    let mut extra = Vec::new();
    for name in ["bash", "zsh", "fish", "nu", "pwsh", "powershell", "cmd"] {
        let executable = if cfg!(windows) {
            format!("{name}.exe")
        } else {
            name.to_owned()
        };
        if let Some(found) = std::env::split_paths(&path_var)
            .map(|dir| dir.join(&executable))
            .find(|file| file.is_file())
        {
            extra.push(found.display().to_string());
        }
    }
    if cfg!(windows) {
        for candidate in [
            r"C:\Program Files\Git\bin\bash.exe",
            r"C:\cygwin64\bin\bash.exe",
            r"C:\cygwin\bin\bash.exe",
            r"C:\msys64\usr\bin\bash.exe",
        ] {
            extra.push(candidate.to_owned());
        }
    }
    ShellProbe {
        etc_shells: std::fs::read_to_string("/etc/shells").unwrap_or_default(),
        default_shell: std::env::var(if cfg!(windows) { "COMSPEC" } else { "SHELL" })
            .ok()
            .filter(|shell| !shell.is_empty()),
        extra,
        exists: Box::new(|path| std::path::Path::new(path).is_file()),
    }
}

/// Expands `$NAME`, or `%NAME%` on Windows, from `lookup`, as Tabby does for profile
/// environments. Unknown names become empty.
#[must_use]
pub fn substitute_env(
    value: &str,
    windows: bool,
    lookup: impl Fn(&str) -> Option<String>,
) -> String {
    let is_word = |c: char| c.is_ascii_alphanumeric() || c == '_';
    let mut out = String::with_capacity(value.len());
    let mut rest = value;
    let marker = if windows { '%' } else { '$' };
    while let Some(start) = rest.find(marker) {
        out.push_str(&rest[..start]);
        let after = &rest[start + 1..];
        let length = after.find(|c: char| !is_word(c)).unwrap_or(after.len());
        let closed = !windows || after[length..].starts_with('%');
        if length == 0 || !closed {
            out.push(marker);
            rest = after;
            continue;
        }
        out.push_str(&lookup(&after[..length]).unwrap_or_default());
        rest = &after[length + usize::from(windows)..];
    }
    out.push_str(rest);
    out
}

/// The value a profile keeps for an environment variable stored in the secret store.
#[must_use]
pub fn env_reference(profile_id: &str, name: &str) -> String {
    format!("secret:env/{profile_id}/{name}")
}

/// The secret store entry behind an environment value, if it is a reference.
#[must_use]
pub fn env_secret_key(value: &str) -> Option<&str> {
    secret_key(value).filter(|key| key.starts_with("env/"))
}

/// The value a login script keeps for text stored in the secret store.
#[must_use]
pub fn script_reference(profile_id: &str, index: usize) -> String {
    format!("secret:script/{profile_id}/{index}")
}

/// The secret store entry behind any `secret:` reference.
#[must_use]
pub fn secret_key(value: &str) -> Option<&str> {
    value.strip_prefix("secret:")
}
