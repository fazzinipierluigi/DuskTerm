//! Splits the syncable configuration into sections.

use crate::engine::SyncError;
use dt_config::{Appearance, Config, General, ProfileConfig, ProfileGroup, TerminalSettings};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;

/// Names of the synchronized sections.
pub const SECTIONS: [&str; 4] = ["settings", "profiles", "hotkeys", "themes"];

/// Serialized sections by name.
pub type Sections = BTreeMap<String, String>;

pub(crate) const SCHEMA: u32 = 1;

#[derive(Deserialize, Serialize)]
struct SettingsSection {
    general: General,
    appearance: Appearance,
    terminal: TerminalSettings,
    modules: BTreeMap<String, bool>,
}

#[derive(Deserialize, Serialize)]
struct ProfilesSection {
    profiles: Vec<ProfileConfig>,
    groups: Vec<ProfileGroup>,
}

#[derive(Deserialize, Serialize)]
struct HotkeysSection {
    hotkeys: BTreeMap<String, Vec<String>>,
}

#[derive(Deserialize, Serialize)]
struct ThemesSection {
    color_scheme: String,
}

fn encode<T: Serialize>(value: &T) -> Result<String, SyncError> {
    toml::to_string(value).map_err(|_| SyncError::Corrupt("section cannot be serialized"))
}

fn decode<'a, T: Deserialize<'a>>(text: &'a str) -> Result<T, SyncError> {
    toml::from_str(text).map_err(|_| SyncError::Corrupt("section cannot be read"))
}

/// Extracts sections. Module settings and device state are never included.
pub(crate) fn extract(config: &Config) -> Result<Sections, SyncError> {
    let mut appearance = config.appearance.clone();
    // The color scheme has its own section, so changing it does not conflict with other settings.
    appearance.color_scheme.clear();
    let settings = SettingsSection {
        general: config.general.clone(),
        appearance,
        terminal: config.terminal.clone(),
        modules: config.modules.clone(),
    };
    let profiles = ProfilesSection {
        profiles: config.profiles.clone(),
        groups: config.groups.clone(),
    };
    let hotkeys = HotkeysSection {
        hotkeys: config.hotkeys.clone(),
    };
    let themes = ThemesSection {
        color_scheme: config.appearance.color_scheme.clone(),
    };
    Ok(Sections::from([
        ("settings".to_owned(), encode(&settings)?),
        ("profiles".to_owned(), encode(&profiles)?),
        ("hotkeys".to_owned(), encode(&hotkeys)?),
        ("themes".to_owned(), encode(&themes)?),
    ]))
}

/// Applies sections to a configuration, leaving the others untouched.
pub(crate) fn apply(
    config: &mut Config,
    sections: &Sections,
    skip: impl Fn(&str) -> bool,
) -> Result<(), SyncError> {
    let wanted = |name: &str| sections.get(name).filter(|_| !skip(name));
    if let Some(text) = wanted("settings") {
        let section: SettingsSection = decode(text)?;
        let scheme = std::mem::take(&mut config.appearance.color_scheme);
        config.general = section.general;
        config.appearance = section.appearance;
        config.appearance.color_scheme = scheme;
        config.terminal = section.terminal;
        config.modules = section.modules;
    }
    if let Some(text) = wanted("profiles") {
        let section: ProfilesSection = decode(text)?;
        config.profiles = section.profiles;
        config.groups = section.groups;
    }
    if let Some(text) = wanted("hotkeys") {
        let section: HotkeysSection = decode(text)?;
        config.hotkeys = section.hotkeys;
    }
    if let Some(text) = wanted("themes") {
        let section: ThemesSection = decode(text)?;
        config.appearance.color_scheme = section.color_scheme;
    }
    config.sanitize();
    Ok(())
}

/// The synchronized document.
#[derive(Deserialize, Serialize)]
pub(crate) struct Manifest {
    pub schema: u32,
    pub device: String,
    pub timestamp: u64,
    /// Grows with every push and is authenticated, so an old payload cannot be replayed.
    #[serde(default)]
    pub generation: u64,
    pub hash: String,
    pub sections: Sections,
}

pub(crate) fn sections_hash(sections: &Sections) -> String {
    let mut hasher = Sha256::new();
    for (name, text) in sections {
        hasher.update((name.len() as u64).to_le_bytes());
        hasher.update(name.as_bytes());
        hasher.update((text.len() as u64).to_le_bytes());
        hasher.update(text.as_bytes());
    }
    hasher
        .finalize()
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            use std::fmt::Write;
            let _ = write!(out, "{byte:02x}");
            out
        })
}
