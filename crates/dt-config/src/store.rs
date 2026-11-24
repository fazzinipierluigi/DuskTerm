//! Loads and atomically saves configuration files.

use crate::migrate::{CURRENT_VERSION, file_version, migrate};
use crate::schema::{Config, LocalState};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use toml::{Table, Value};

const CONFIG_FILE: &str = "config.toml";
const LOCAL_FILE: &str = "local.toml";

/// Storage failure.
#[derive(Debug, Error)]
pub enum ConfigError {
    #[error("configuration I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("invalid configuration: {0}")]
    Invalid(String),
    #[error("could not serialize configuration: {0}")]
    Serialize(String),
    #[error("the configuration file is protected: {0}")]
    ReadOnly(String),
}

/// How a file was loaded.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadStatus {
    Missing,
    Loaded,
    Migrated { from: u32 },
    NewerVersion { found: u32 },
    Invalid { message: String },
}

/// Result of opening a store.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct LoadReport {
    pub config: LoadStatus,
    pub local: LoadStatus,
}

/// Owns configuration state and its files.
pub struct ConfigStore {
    dir: PathBuf,
    config: Config,
    local: LocalState,
    raw: Table,
    protected: Option<String>,
}

/// Writes a file through a synced temporary file and a rename.
///
/// # Errors
/// Returns an error if any file operation fails.
pub fn write_atomic(path: &Path, text: &str) -> Result<(), ConfigError> {
    let temp = path.with_extension(format!("tmp{}", std::process::id()));
    let result = (|| {
        let mut file = fs::File::create(&temp)?;
        file.write_all(text.as_bytes())?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(ConfigError::from)
}

/// Overlays known values on the raw table, so unknown keys survive a save.
fn merge(target: &mut Table, source: Table) {
    for (key, value) in source {
        match (target.get_mut(&key), value) {
            (Some(Value::Table(existing)), Value::Table(incoming)) => merge(existing, incoming),
            (_, value) => {
                target.insert(key, value);
            }
        }
    }
}

fn parse_config(text: &str) -> Result<(Config, Table, u32), String> {
    let mut table: Table = text
        .parse()
        .map_err(|error: toml::de::Error| error.to_string())?;
    let version = file_version(&table);
    if version < CURRENT_VERSION {
        migrate(&mut table, version);
    }
    let config: Config = table
        .clone()
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    Ok((config, table, version))
}

impl ConfigStore {
    /// Opens the store. Invalid or newer files are kept untouched and block saving.
    ///
    /// # Errors
    /// Returns an error if the directory cannot be created or a migration cannot be written.
    pub fn open(dir: &Path) -> Result<(Self, LoadReport), ConfigError> {
        fs::create_dir_all(dir)?;
        let mut store = Self {
            dir: dir.to_path_buf(),
            config: Config::default(),
            local: LocalState::default(),
            raw: Table::new(),
            protected: None,
        };
        let config = store.load_config()?;
        let local = store.load_local();
        Ok((store, LoadReport { config, local }))
    }

    fn config_path(&self) -> PathBuf {
        self.dir.join(CONFIG_FILE)
    }

    fn load_config(&mut self) -> Result<LoadStatus, ConfigError> {
        let path = self.config_path();
        let text = match fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                return Ok(LoadStatus::Missing);
            }
            Err(error) => return Err(error.into()),
        };
        match parse_config(&text) {
            Ok((config, raw, version)) => {
                self.config = config;
                self.raw = raw;
                if version > CURRENT_VERSION {
                    self.protected = Some(format!(
                        "it was written by a newer version (schema {version})"
                    ));
                    return Ok(LoadStatus::NewerVersion { found: version });
                }
                if version < CURRENT_VERSION {
                    fs::write(
                        self.dir.join(format!("{CONFIG_FILE}.v{version}.bak")),
                        &text,
                    )?;
                    self.save()?;
                    return Ok(LoadStatus::Migrated { from: version });
                }
                Ok(LoadStatus::Loaded)
            }
            Err(message) => {
                self.protected = Some(format!("it contains errors: {message}"));
                Ok(LoadStatus::Invalid { message })
            }
        }
    }

    fn load_local(&mut self) -> LoadStatus {
        let Ok(text) = fs::read_to_string(self.dir.join(LOCAL_FILE)) else {
            return LoadStatus::Missing;
        };
        match toml::from_str(&text) {
            Ok(local) => {
                self.local = local;
                LoadStatus::Loaded
            }
            Err(error) => LoadStatus::Invalid {
                message: error.to_string(),
            },
        }
    }

    #[must_use]
    pub const fn config(&self) -> &Config {
        &self.config
    }

    pub const fn config_mut(&mut self) -> &mut Config {
        &mut self.config
    }

    #[must_use]
    pub const fn local(&self) -> &LocalState {
        &self.local
    }

    pub const fn local_mut(&mut self) -> &mut LocalState {
        &mut self.local
    }

    /// Path of the syncable configuration file.
    #[must_use]
    pub fn path(&self) -> PathBuf {
        self.config_path()
    }

    /// Why saving is blocked, if it is.
    #[must_use]
    pub fn protected_reason(&self) -> Option<&str> {
        self.protected.as_deref()
    }

    /// Saves both files atomically, preserving unknown configuration keys.
    ///
    /// # Errors
    /// Returns [`ConfigError::ReadOnly`] if the file on disk must not be overwritten.
    pub fn save(&mut self) -> Result<(), ConfigError> {
        if let Some(reason) = &self.protected {
            return Err(ConfigError::ReadOnly(reason.clone()));
        }
        let known = Table::try_from(&self.config)
            .map_err(|error| ConfigError::Serialize(error.to_string()))?;
        merge(&mut self.raw, known);
        let text = toml::to_string_pretty(&self.raw)
            .map_err(|error| ConfigError::Serialize(error.to_string()))?;
        write_atomic(&self.config_path(), &text)?;
        let local = toml::to_string_pretty(&self.local)
            .map_err(|error| ConfigError::Serialize(error.to_string()))?;
        write_atomic(&self.dir.join(LOCAL_FILE), &local)
    }

    /// Reloads the configuration file. On error the last valid configuration stays active.
    ///
    /// # Errors
    /// Returns [`ConfigError::Invalid`] if the file cannot be parsed.
    pub fn reload(&mut self) -> Result<(), ConfigError> {
        let text = fs::read_to_string(self.config_path())?;
        match parse_config(&text) {
            Ok((config, raw, version)) => {
                self.config = config;
                self.raw = raw;
                self.protected = (version > CURRENT_VERSION)
                    .then(|| format!("it was written by a newer version (schema {version})"));
                Ok(())
            }
            Err(message) => {
                self.protected = Some(format!("it contains errors: {message}"));
                Err(ConfigError::Invalid(message))
            }
        }
    }
}
