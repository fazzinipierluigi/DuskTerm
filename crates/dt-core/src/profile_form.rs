//! The profile form of the settings page: which fields each kind of profile shows, how a form
//! becomes a profile, and the list operations on profiles, as in Tabby's profile editor.

use dt_config::{Config, ProfileConfig, SerialProfile, SshProfile, TelnetProfile};
use std::collections::BTreeMap;
use std::fmt;

const SSH_PORT: u16 = 22;
const TELNET_PORT: u16 = 23;
const SERIAL_BAUD: u32 = 9600;

/// What a profile opens.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProfileKind {
    Local,
    Ssh,
    Telnet,
    Serial,
}

impl ProfileKind {
    pub const ALL: [Self; 4] = [Self::Local, Self::Ssh, Self::Telnet, Self::Serial];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::Local => "Local terminal",
            Self::Ssh => "SSH connection",
            Self::Telnet => "Telnet connection",
            Self::Serial => "Serial connection",
        }
    }

    #[must_use]
    pub fn of(profile: &ProfileConfig) -> Self {
        if profile.ssh.is_some() {
            Self::Ssh
        } else if profile.telnet.is_some() {
            Self::Telnet
        } else if profile.serial.is_some() {
            Self::Serial
        } else {
            Self::Local
        }
    }
}

/// One field of the form.
#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum FieldId {
    Name,
    Group,
    Command,
    Args,
    Cwd,
    Host,
    Port,
    User,
    KeyFile,
    SerialPort,
    Baud,
}

/// How a field is shown.
#[derive(Clone, Copy, Debug)]
pub struct FieldSpec {
    pub id: FieldId,
    pub label: &'static str,
    pub placeholder: &'static str,
}

const fn spec(id: FieldId, label: &'static str, placeholder: &'static str) -> FieldSpec {
    FieldSpec {
        id,
        label,
        placeholder,
    }
}

const NAME: FieldSpec = spec(FieldId::Name, "Name", "");
const GROUP: FieldSpec = spec(FieldId::Group, "Group", "Ungrouped");
const LOCAL: [FieldSpec; 5] = [
    NAME,
    GROUP,
    spec(FieldId::Command, "Command", "/bin/bash"),
    spec(FieldId::Args, "Arguments", "Separated by spaces"),
    spec(FieldId::Cwd, "Working directory", "Home directory"),
];
const SSH: [FieldSpec; 6] = [
    NAME,
    GROUP,
    spec(FieldId::Host, "Host", "example.org"),
    spec(FieldId::Port, "Port", "22"),
    spec(FieldId::User, "Username", "root"),
    spec(
        FieldId::KeyFile,
        "Private key",
        "None: the password is asked and kept in the vault or keychain",
    ),
];
const TELNET: [FieldSpec; 4] = [
    NAME,
    GROUP,
    spec(FieldId::Host, "Host", "192.168.1.1"),
    spec(FieldId::Port, "Port", "23"),
];
const SERIAL: [FieldSpec; 4] = [
    NAME,
    GROUP,
    spec(FieldId::SerialPort, "Device", "/dev/ttyUSB0"),
    spec(FieldId::Baud, "Baud rate", "9600"),
];

/// The fields a kind of profile shows, in order.
#[must_use]
pub const fn fields(kind: ProfileKind) -> &'static [FieldSpec] {
    match kind {
        ProfileKind::Local => &LOCAL,
        ProfileKind::Ssh => &SSH,
        ProfileKind::Telnet => &TELNET,
        ProfileKind::Serial => &SERIAL,
    }
}

/// Why a form cannot be saved.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum FormError {
    MissingCommand,
    MissingHost,
    MissingUser,
    BadPort,
    MissingSerialPort,
    BadBaud,
}

impl FormError {
    /// The field to focus so the user can fix it.
    #[must_use]
    pub const fn field(self) -> FieldId {
        match self {
            Self::MissingCommand => FieldId::Command,
            Self::MissingHost => FieldId::Host,
            Self::MissingUser => FieldId::User,
            Self::BadPort => FieldId::Port,
            Self::MissingSerialPort => FieldId::SerialPort,
            Self::BadBaud => FieldId::Baud,
        }
    }
}

impl fmt::Display for FormError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(match self {
            Self::MissingCommand => "Enter the command to run",
            Self::MissingHost => "Enter the host",
            Self::MissingUser => "Enter the username",
            Self::BadPort => "The port must be a number from 1 to 65535",
            Self::MissingSerialPort => "Enter the serial device",
            Self::BadBaud => "The baud rate must be a number",
        })
    }
}

impl std::error::Error for FormError {}

/// A profile being created or edited.
#[derive(Clone, Debug)]
pub struct ProfileForm {
    kind: ProfileKind,
    values: BTreeMap<FieldId, String>,
    /// The edited profile, so fields the form does not show are kept.
    original: Option<ProfileConfig>,
}

impl ProfileForm {
    #[must_use]
    pub const fn new(kind: ProfileKind) -> Self {
        Self {
            kind,
            values: BTreeMap::new(),
            original: None,
        }
    }

    #[must_use]
    pub fn edit(profile: &ProfileConfig) -> Self {
        let mut form = Self::new(ProfileKind::of(profile));
        form.set(FieldId::Name, &profile.name);
        form.set(FieldId::Group, profile.group.as_deref().unwrap_or_default());
        form.set(FieldId::Command, &profile.command);
        form.set(FieldId::Args, &profile.args.join(" "));
        form.set(FieldId::Cwd, profile.cwd.as_deref().unwrap_or_default());
        if let Some(ssh) = &profile.ssh {
            form.set(FieldId::Host, &ssh.host);
            form.set(FieldId::Port, &ssh.port.to_string());
            form.set(FieldId::User, &ssh.user);
            form.set(
                FieldId::KeyFile,
                ssh.private_keys.first().map_or("", String::as_str),
            );
        }
        if let Some(telnet) = &profile.telnet {
            form.set(FieldId::Host, &telnet.host);
            form.set(FieldId::Port, &telnet.port.to_string());
        }
        if let Some(serial) = &profile.serial {
            form.set(FieldId::SerialPort, &serial.port);
            form.set(FieldId::Baud, &serial.baud.to_string());
        }
        form.original = Some(profile.clone());
        form
    }

    /// A new profile with the settings of `profile`, as Tabby's Duplicate and base profiles.
    #[must_use]
    pub fn copy_of(profile: &ProfileConfig, name: &str) -> Self {
        let mut copy = profile.clone();
        copy.id.clear();
        let mut form = Self::edit(&copy);
        form.set(FieldId::Name, name);
        form
    }

    #[must_use]
    pub const fn kind(&self) -> ProfileKind {
        self.kind
    }

    /// Switches kind. Shared fields, such as the host, keep their value; the port resets to the
    /// new kind's default when it was the old one's.
    pub fn set_kind(&mut self, kind: ProfileKind) {
        let default_port = |kind| match kind {
            ProfileKind::Ssh => Some(SSH_PORT.to_string()),
            ProfileKind::Telnet => Some(TELNET_PORT.to_string()),
            _ => None,
        };
        if self.values.get(&FieldId::Port) == default_port(self.kind).as_ref() {
            self.values.remove(&FieldId::Port);
        }
        self.kind = kind;
    }

    /// Whether this form edits an existing profile.
    #[must_use]
    pub fn is_new(&self) -> bool {
        self.original
            .as_ref()
            .is_none_or(|profile| profile.id.is_empty())
    }

    #[must_use]
    pub fn value(&self, field: FieldId) -> &str {
        self.values.get(&field).map_or("", String::as_str)
    }

    pub fn set(&mut self, field: FieldId, value: &str) {
        self.values.insert(field, value.to_owned());
    }

    fn text(&self, field: FieldId) -> Option<String> {
        let value = self.value(field).trim();
        (!value.is_empty()).then(|| value.to_owned())
    }

    fn port(&self, default: u16) -> Result<u16, FormError> {
        self.text(FieldId::Port).map_or(Ok(default), |port| {
            port.parse()
                .ok()
                .filter(|&port| port > 0)
                .ok_or(FormError::BadPort)
        })
    }

    /// The profile this form describes, with a new unique id when it is new.
    ///
    /// # Errors
    /// Returns the first field that is missing or invalid.
    pub fn build(&self, config: &Config) -> Result<ProfileConfig, FormError> {
        let name = self.text(FieldId::Name);
        let mut profile = self.original.clone().unwrap_or_default();
        profile.group = self.text(FieldId::Group);
        profile.ssh = None;
        profile.telnet = None;
        profile.serial = None;
        let login_scripts = self.original_scripts();
        match self.kind {
            ProfileKind::Local => {
                profile.command = self
                    .text(FieldId::Command)
                    .ok_or(FormError::MissingCommand)?;
                profile.args = self
                    .value(FieldId::Args)
                    .split_whitespace()
                    .map(str::to_owned)
                    .collect();
                profile.cwd = self.text(FieldId::Cwd);
            }
            ProfileKind::Ssh => {
                let host = self.text(FieldId::Host).ok_or(FormError::MissingHost)?;
                let user = self.text(FieldId::User).ok_or(FormError::MissingUser)?;
                profile.ssh = Some(SshProfile {
                    host,
                    port: self.port(SSH_PORT)?,
                    user,
                    auth: self.original_ssh().and_then(|ssh| ssh.auth),
                    private_keys: self.private_keys(),
                    key_file: None,
                    login_scripts,
                });
            }
            ProfileKind::Telnet => {
                let host = self.text(FieldId::Host).ok_or(FormError::MissingHost)?;
                profile.telnet = Some(TelnetProfile {
                    host,
                    port: self.port(TELNET_PORT)?,
                    login_scripts,
                });
            }
            ProfileKind::Serial => {
                let port = self
                    .text(FieldId::SerialPort)
                    .ok_or(FormError::MissingSerialPort)?;
                let baud = self.text(FieldId::Baud).map_or(Ok(SERIAL_BAUD), |baud| {
                    baud.parse()
                        .ok()
                        .filter(|&baud| baud > 0)
                        .ok_or(FormError::BadBaud)
                })?;
                profile.serial = Some(SerialProfile {
                    port,
                    baud,
                    login_scripts,
                });
            }
        }
        // As Tabby's getSuggestedName for a profile saved without a name.
        profile.name = name.unwrap_or_else(|| suggested_name(&profile));
        if profile.id.is_empty() {
            profile.id = unique_id(config, &profile.name);
        }
        Ok(profile)
    }

    fn original_ssh(&self) -> Option<&SshProfile> {
        self.original
            .as_ref()
            .and_then(|profile| profile.ssh.as_ref())
    }

    /// The key field replaces the first key; further keys of the edited profile are kept.
    fn private_keys(&self) -> Vec<String> {
        let rest = self.original_ssh().map_or_else(Vec::new, |ssh| {
            ssh.private_keys.iter().skip(1).cloned().collect()
        });
        self.text(FieldId::KeyFile)
            .into_iter()
            .chain(rest)
            .collect()
    }

    fn original_scripts(&self) -> Vec<dt_config::LoginScript> {
        let Some(original) = &self.original else {
            return Vec::new();
        };
        [
            original.ssh.as_ref().map(|ssh| &ssh.login_scripts),
            original.telnet.as_ref().map(|telnet| &telnet.login_scripts),
            original.serial.as_ref().map(|serial| &serial.login_scripts),
        ]
        .into_iter()
        .flatten()
        .next()
        .cloned()
        .unwrap_or_default()
    }
}

/// Tabby's suggested name: `user@host:port` for SSH, `host:port` for Telnet, the serial port,
/// or the local command.
fn suggested_name(profile: &ProfileConfig) -> String {
    if let Some(ssh) = &profile.ssh {
        return format!("{}@{}:{}", ssh.user, ssh.host, ssh.port);
    }
    if let Some(telnet) = &profile.telnet {
        return format!("{}:{}", telnet.host, telnet.port);
    }
    if let Some(serial) = &profile.serial {
        return serial.port.clone();
    }
    profile.command.clone()
}

fn unique_id(config: &Config, name: &str) -> String {
    let slug: String = name
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_lowercase()
            } else {
                '-'
            }
        })
        .collect();
    let slug = slug.trim_matches('-');
    let base = if slug.is_empty() {
        "user:profile".to_owned()
    } else {
        format!("user:{slug}")
    };
    let taken = |id: &str| config.profiles.iter().any(|profile| profile.id == id);
    if !taken(&base) {
        return base;
    }
    // At most one more id than there are profiles can be taken.
    (2..=config.profiles.len() + 2)
        .map(|n| format!("{base}-{n}"))
        .find(|id| !taken(id))
        .unwrap_or(base)
}

/// Adds the profile, or replaces the one with the same id.
pub fn save(config: &mut Config, profile: ProfileConfig) {
    if let Some(slot) = config.profiles.iter_mut().find(|p| p.id == profile.id) {
        *slot = profile;
    } else {
        config.profiles.push(profile);
    }
}

/// Copies a profile after it, as Tabby's Duplicate. Returns the copy's id.
pub fn duplicate(config: &mut Config, id: &str) -> Option<String> {
    let index = config
        .profiles
        .iter()
        .position(|profile| profile.id == id)?;
    let mut copy = config.profiles[index].clone();
    copy.name = format!("{} (copy)", copy.name);
    copy.id = unique_id(config, &copy.name);
    let copy_id = copy.id.clone();
    config.profiles.insert(index + 1, copy);
    Some(copy_id)
}

/// Removes a profile. False when there is none with that id.
pub fn delete(config: &mut Config, id: &str) -> bool {
    let before = config.profiles.len();
    config.profiles.retain(|profile| profile.id != id);
    config.profiles.len() != before
}

/// A one-line description, as Tabby's providers give it: the SSH host, the Telnet `host:port`,
/// the serial port, or the local command.
#[must_use]
pub fn describe(profile: &ProfileConfig) -> String {
    if let Some(ssh) = &profile.ssh {
        return ssh.host.clone();
    }
    if let Some(telnet) = &profile.telnet {
        return format!("{}:{}", telnet.host, telnet.port);
    }
    if let Some(serial) = &profile.serial {
        return serial.port.clone();
    }
    profile.command.clone()
}
