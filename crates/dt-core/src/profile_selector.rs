//! The profile selector's options, quick connect and profile descriptions, as Tabby's
//! `ProfilesService.showProfileSelector` and the profile providers.

use crate::profiles::Profile;
use crate::selector::SelectorOption;
use dt_config::{Config, ProfileConfig, SshProfile, TelnetProfile};

pub use crate::profile_form::describe;

const SSH_PORT: u16 = 22;
const TELNET_PORT: u16 = 23;
/// Tabby stops resolving parent groups after this many levels, so a loop cannot hang.
const MAX_GROUP_DEPTH: usize = 30;
const GROUP_SEPARATOR: &str = " 🡒 ";
const QUICK_CONNECT_PATTERN: &str = "Connect to \"%s\"...";

/// Badge color of a profile kind, as Tabby's `getTypeColorClass`.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum TypeColor {
    Secondary,
    Info,
    Success,
    Warning,
}

/// Splits Tabby's `host`, `[host]:port` or `host:port`. `None` for an empty host or a bad port.
fn host_port(text: &str, default: u16) -> Option<(String, u16)> {
    let (host, port) = if let Some(rest) = text.strip_prefix('[') {
        let (host, after) = rest.split_once(']')?;
        let port = after.strip_prefix(':').map_or(Ok(default), str::parse);
        (host, port.ok()?)
    } else if let Some((host, port)) = text.split_once(':') {
        (host, port.parse().ok()?)
    } else {
        (text, default)
    };
    (!host.is_empty() && port > 0).then(|| (host.to_owned(), port))
}

/// Parses quick connect input for SSH: `[user@]host[:port]`, the last `@` ends the user.
#[must_use]
pub fn quick_connect_ssh(query: &str) -> Option<SshProfile> {
    let query = query.trim();
    let (user, rest) = query.rsplit_once('@').unwrap_or(("", query));
    let (host, port) = host_port(rest, SSH_PORT)?;
    Some(SshProfile {
        host,
        port,
        user: user.to_owned(),
        auth: None,
        private_keys: Vec::new(),
        key_file: None,
        login_scripts: Vec::new(),
        forwarded_ports: Vec::new(),
        ..SshProfile::default()
    })
}

/// Parses quick connect input for Telnet: `host[:port]`.
#[must_use]
pub fn quick_connect_telnet(query: &str) -> Option<TelnetProfile> {
    let (host, port) = host_port(query.trim(), TELNET_PORT)?;
    Some(TelnetProfile {
        host,
        port,
        login_scripts: Vec::new(),
    })
}

/// The quick connect text that opens this profile, as Tabby's `intoQuickConnectString`.
#[must_use]
pub fn quick_connect_string(profile: &ProfileConfig) -> Option<String> {
    if let Some(ssh) = &profile.ssh {
        let mut text = ssh.host.clone();
        if ssh.user != "root" {
            text = format!("{}@{text}", ssh.user);
        }
        if ssh.port != SSH_PORT {
            text = format!("{text}:{}", ssh.port);
        }
        return Some(text);
    }
    profile.telnet.as_ref().map(|telnet| {
        if telnet.port == TELNET_PORT {
            telnet.host.clone()
        } else {
            format!("{}:{}", telnet.host, telnet.port)
        }
    })
}

/// The kind's name on the badge; local profiles have none.
#[must_use]
pub const fn type_label(profile: &ProfileConfig) -> &'static str {
    if profile.ssh.is_some() {
        "SSH"
    } else if profile.telnet.is_some() {
        "Telnet"
    } else if profile.serial.is_some() {
        "Serial"
    } else {
        ""
    }
}

#[must_use]
pub const fn type_color(profile: &ProfileConfig) -> TypeColor {
    if profile.ssh.is_some() {
        TypeColor::Secondary
    } else if profile.telnet.is_some() {
        TypeColor::Info
    } else if profile.serial.is_some() {
        TypeColor::Success
    } else {
        TypeColor::Warning
    }
}

/// Names from the root group to `group_id`. An id with no group is a plain group name.
#[must_use]
pub fn group_path(config: &Config, group_id: &str) -> Vec<String> {
    let mut names = Vec::new();
    let mut current = Some(group_id);
    while let Some(id) = current.filter(|id| !id.is_empty()) {
        if names.len() > MAX_GROUP_DEPTH {
            break;
        }
        if let Some(group) = config.groups.iter().find(|group| group.id == id) {
            names.push(group.name.clone());
            current = group.parent.as_deref();
        } else {
            names.push(id.to_owned());
            current = None;
        }
    }
    names.reverse();
    names
}

/// The group's own name, or the id itself when no group has it.
fn group_name(config: &Config, group_id: &str) -> String {
    config
        .groups
        .iter()
        .find(|group| group.id == group_id)
        .map_or_else(|| group_id.to_owned(), |group| group.name.clone())
}

/// A detected shell as a profile, so both kinds share descriptions and options.
fn builtin_config(profile: &Profile) -> ProfileConfig {
    ProfileConfig {
        id: profile.id.clone(),
        name: profile.name.clone(),
        command: profile.command.clone(),
        args: profile.args.clone(),
        icon: profile.icon.clone(),
        color: profile.color.clone(),
        ..ProfileConfig::default()
    }
}

/// Tabby's `selectorOptionForProfile`.
fn profile_option(config: &Config, profile: &ProfileConfig) -> SelectorOption {
    let group = profile
        .group
        .as_deref()
        .map(|id| group_path(config, id).join(GROUP_SEPARATOR))
        .filter(|path| !path.is_empty());
    SelectorOption {
        id: format!("profile:{}", profile.id),
        name: profile.name.clone(),
        group,
        description: Some(describe(profile)),
        icon: profile.icon.clone(),
        color: profile.color.clone(),
        weight: 1,
        free_input_pattern: None,
        free_input_equivalent: quick_connect_string(profile),
    }
}

/// The module a connection profile needs (`ssh`, `telnet` or `serial`); `None` for a local
/// shell. The module ids are the app's.
#[must_use]
pub fn profile_kind(profile: &ProfileConfig) -> Option<&'static str> {
    if profile.ssh.is_some() {
        Some("ssh")
    } else if profile.telnet.is_some() {
        Some("telnet")
    } else if profile.serial.is_some() {
        Some("serial")
    } else {
        None
    }
}

/// The note on a profile whose module is off.
fn module_off_note(kind: &str) -> String {
    let name = match kind {
        "ssh" => "SSH",
        "telnet" => "Telnet",
        "serial" => "Serial",
        other => other,
    };
    format!("{name} module is off")
}

/// The options of the profile selector, as Tabby's `showProfileSelector`.
#[must_use]
///
/// `off` lists the connection kinds whose module is off ([`profile_kind`]): their profiles stay,
/// marked and with the id `module-off:<kind>:<profile id>` instead of `profile:<id>`, and their
/// quick connect is left out.
pub fn profile_options(
    config: &Config,
    builtin: &[Profile],
    recent: &[String],
    off: &[&str],
) -> Vec<SelectorOption> {
    let builtins: Vec<ProfileConfig> = builtin.iter().map(builtin_config).collect();
    let find = |id: &str| {
        config
            .profiles
            .iter()
            .chain(&builtins)
            .find(|profile| profile.id == id)
    };
    let recent: Vec<&ProfileConfig> = recent
        .iter()
        .filter_map(|id| find(id))
        .filter(|profile| profile_kind(profile).is_none_or(|kind| !off.contains(&kind)))
        .take(config.terminal.show_recent_profiles)
        .collect();
    let count = i32::try_from(recent.len()).unwrap_or(i32::MAX);
    let mut options: Vec<SelectorOption> = recent
        .iter()
        .zip(0..)
        .map(|(profile, index)| SelectorOption {
            id: format!("recent:{}", profile.id),
            group: Some("Recent".to_owned()),
            icon: Some("fas fa-history".to_owned()),
            weight: index - (count + 1),
            ..profile_option(config, profile)
        })
        .collect();
    if !recent.is_empty() {
        options.push(SelectorOption {
            id: "clear-recent".to_owned(),
            name: "Clear recent profiles".to_owned(),
            group: Some("Recent".to_owned()),
            icon: Some("fas fa-eraser".to_owned()),
            weight: -1,
            ..SelectorOption::default()
        });
    }
    let show_builtin = config.terminal.show_builtin_profiles;
    let custom = config.profiles.iter().map(|profile| (profile, false));
    let detected = builtins
        .iter()
        .filter(|_| show_builtin)
        .map(|profile| (profile, true));
    for (profile, is_builtin) in custom.chain(detected) {
        if config.profile_blacklist.contains(&profile.id) {
            continue;
        }
        let mut option = profile_option(config, profile);
        if is_builtin {
            option.group = Some("Built-in".to_owned());
            option.weight = 2;
        }
        if show_builtin && option.icon.is_none() {
            option.icon = Some("fas fa-network-wired".to_owned());
        }
        if let Some(kind) = profile_kind(profile).filter(|kind| off.contains(kind)) {
            option.id = format!("module-off:{kind}:{}", profile.id);
            option.description = Some(module_off_note(kind));
        }
        options.push(option);
    }
    options.push(SelectorOption {
        id: "manage-profiles".to_owned(),
        name: "Manage profiles".to_owned(),
        icon: Some("fas fa-window-restore".to_owned()),
        weight: 10,
        ..SelectorOption::default()
    });
    for (kind, label) in [("ssh", "SSH"), ("telnet", "TELNET")] {
        if off.contains(&kind) {
            continue;
        }
        options.push(SelectorOption {
            id: format!("quick:{kind}"),
            name: "Quick connect".to_owned(),
            description: Some(format!("({label})")),
            icon: Some("fas fa-arrow-right".to_owned()),
            weight: i32::from(config.default_quick_connect != kind),
            free_input_pattern: Some(QUICK_CONNECT_PATTERN.to_owned()),
            ..SelectorOption::default()
        });
    }
    options
}

/// The options of "Select a base profile to use as a template", as Tabby's `newProfile`.
#[must_use]
///
/// Templates and profiles of a kind in `off` (its module is off) are left out.
pub fn base_profile_options(
    config: &Config,
    builtin: &[Profile],
    off: &[&str],
) -> Vec<SelectorOption> {
    let templates = [
        ("template:ssh", "SSH connection", "fas fa-desktop"),
        ("template:telnet", "Telnet session", "fas fa-network-wired"),
        ("template:serial", "Serial connection", "fas fa-microchip"),
    ];
    let mut options: Vec<SelectorOption> = templates
        .into_iter()
        .filter(|(id, _, _)| {
            id.strip_prefix("template:")
                .is_none_or(|kind| !off.contains(&kind))
        })
        .map(|(id, name, icon)| SelectorOption {
            id: id.to_owned(),
            name: name.to_owned(),
            group: Some("Template".to_owned()),
            icon: Some(icon.to_owned()),
            weight: 0,
            ..SelectorOption::default()
        })
        .collect();
    let builtins: Vec<ProfileConfig> = builtin.iter().map(builtin_config).collect();
    for profile in config.profiles.iter().chain(&builtins) {
        if config.profile_blacklist.contains(&profile.id)
            || profile_kind(profile).is_some_and(|kind| off.contains(&kind))
        {
            continue;
        }
        let name = match profile.group.as_deref() {
            Some(group) => format!("{} / {}", group_name(config, group), profile.name),
            None => profile.name.clone(),
        };
        options.push(SelectorOption {
            id: format!("profile:{}", profile.id),
            name,
            group: Some("Duplicate an existing profile".to_owned()),
            description: Some(describe(profile)),
            icon: profile.icon.clone(),
            weight: 1,
            ..SelectorOption::default()
        });
    }
    options
}
