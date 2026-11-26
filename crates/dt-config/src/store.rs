//! Loads and atomically saves configuration files.

use crate::migrate::{CURRENT_VERSION, file_version, migrate};
use crate::schema::{Config, LocalState};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use thiserror::Error;
use toml::Table;
use toml_edit::{ArrayOfTables, DocumentMut, Item, TableLike, Value};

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
    /// The file as written by the user, with comments and unknown keys.
    raw: DocumentMut,
    /// Known settings as last loaded or saved, used to detect removals.
    known: DocumentMut,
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

fn known_document(config: &Config) -> Result<DocumentMut, ConfigError> {
    toml::to_string(config)
        .map_err(|error| ConfigError::Serialize(error.to_string()))?
        .parse()
        .map_err(|error: toml_edit::TomlError| ConfigError::Serialize(error.to_string()))
}

fn plain(value: &Value) -> String {
    let mut value = value.clone();
    value.decor_mut().clear();
    value.to_string()
}

/// Tables copied from the generated document carry its positions, which mean nothing in the
/// user's file: an `[profiles.ssh]` could print under another profile. Without a position,
/// a table prints right after its parent.
fn clear_table_positions(table: &mut toml_edit::Table) {
    table.set_position(None);
    for (_, item) in table.iter_mut() {
        clear_positions(item);
    }
}

fn clear_positions(item: &mut Item) {
    match item {
        Item::Table(table) => clear_table_positions(table),
        Item::ArrayOfTables(tables) => {
            for table in tables.iter_mut() {
                clear_table_positions(table);
            }
        }
        Item::None | Item::Value(_) => {}
    }
}

fn table_id(table: &toml_edit::Table) -> Option<&str> {
    table.get("id").and_then(Item::as_str)
}

fn merge_arrays(target: &mut ArrayOfTables, before: Option<&ArrayOfTables>, after: &ArrayOfTables) {
    let mut merged = ArrayOfTables::new();
    for (position, table) in after.iter().enumerate() {
        let id = table_id(table);
        // Entries without an id, such as quick commands, are matched by position.
        let find = |list: &'_ ArrayOfTables| -> Option<toml_edit::Table> {
            match id {
                Some(id) => list
                    .iter()
                    .find(|entry| table_id(entry) == Some(id))
                    .cloned(),
                None => list
                    .get(position)
                    .filter(|entry| table_id(entry).is_none())
                    .cloned(),
            }
        };
        let entry = if let Some(mut existing) = find(target) {
            let previous = before.and_then(find);
            merge_tables(
                &mut existing,
                previous.as_ref().map(|t| t as &dyn TableLike),
                table,
            );
            existing
        } else {
            let mut fresh = table.clone();
            clear_table_positions(&mut fresh);
            fresh
        };
        merged.push(entry);
    }
    *target = merged;
}

fn merge_item(target: &mut Item, before: Option<&Item>, after: &Item) {
    if let (Some(list), Some(incoming)) =
        (target.as_array_of_tables_mut(), after.as_array_of_tables())
    {
        merge_arrays(list, before.and_then(Item::as_array_of_tables), incoming);
        return;
    }
    if let (Some(table), Some(incoming)) = (target.as_table_like_mut(), after.as_table_like()) {
        merge_tables(table, before.and_then(Item::as_table_like), incoming);
        return;
    }
    match (target.as_value_mut(), after.as_value()) {
        (Some(current), Some(incoming)) => {
            if plain(current) != plain(incoming) {
                let decor = current.decor().clone();
                *current = incoming.clone();
                *current.decor_mut() = decor;
            }
        }
        _ => *target = after.clone(),
    }
}

/// Applies known settings to the user's document, keeping comments and unknown keys.
fn merge_tables(target: &mut dyn TableLike, before: Option<&dyn TableLike>, after: &dyn TableLike) {
    if let Some(before) = before {
        let removed: Vec<String> = before
            .iter()
            .map(|(key, _)| key.to_owned())
            .filter(|key| !after.contains_key(key))
            .collect();
        for key in removed {
            target.remove(&key);
        }
    }
    for (key, item) in after.iter() {
        let previous = before.and_then(|table| table.get(key));
        if let Some(existing) = target.get_mut(key) {
            merge_item(existing, previous, item);
        } else {
            let mut fresh = item.clone();
            clear_positions(&mut fresh);
            target.insert(key, fresh);
        }
    }
}

/// Removes keys that loading moved elsewhere, so the merge does not keep them as unknown keys.
/// `profiles.ssh.key_file` became `profiles.ssh.private_keys`.
fn drop_migrated_keys(document: &mut DocumentMut) {
    let Some(profiles) = document
        .get_mut("profiles")
        .and_then(Item::as_array_of_tables_mut)
    else {
        return;
    };
    for profile in profiles.iter_mut() {
        if let Some(ssh) = profile.get_mut("ssh").and_then(Item::as_table_like_mut) {
            ssh.remove("key_file");
        }
    }
}

fn parse_config(text: &str) -> Result<(Config, DocumentMut, u32), String> {
    let raw: DocumentMut = text
        .parse()
        .map_err(|error: toml_edit::TomlError| error.to_string())?;
    let mut table: Table = text
        .parse()
        .map_err(|error: toml::de::Error| error.to_string())?;
    let version = file_version(&table);
    if version < CURRENT_VERSION {
        migrate(&mut table, version);
    }
    let mut config: Config = table
        .try_into()
        .map_err(|error: toml::de::Error| error.to_string())?;
    config.sanitize();
    Ok((config, raw, version))
}

/// `line L, column C: message`, from a byte offset in `text`.
fn at_offset(text: &str, offset: usize, message: &str) -> String {
    let before = text.get(..offset.min(text.len())).unwrap_or(text);
    let line = before.matches('\n').count() + 1;
    let column = before
        .rsplit('\n')
        .next()
        .map_or(0, |start| start.chars().count())
        + 1;
    format!("line {line}, column {column}: {}", message.trim_end())
}

fn located(text: &str, error: &toml::de::Error) -> ConfigError {
    let offset = error.span().map_or(0, |span| span.start);
    ConfigError::Invalid(at_offset(text, offset, error.message()))
}

#[derive(serde::Deserialize)]
struct VersionOnly {
    version: Option<toml::Spanned<u32>>,
}

/// Checks configuration text as loading reads it: TOML syntax, then the schema's keys and types,
/// then the schema version. A file without a version predates versioning and is migrated.
///
/// # Errors
/// Returns [`ConfigError::Invalid`] with the line and column of the first problem.
pub fn validate_text(text: &str) -> Result<Config, ConfigError> {
    // Deserializing the text itself, not a parsed table, keeps the position of type errors.
    toml::from_str::<Config>(text).map_err(|error| located(text, &error))?;
    let (config, _, version) = parse_config(text).map_err(ConfigError::Invalid)?;
    if version > CURRENT_VERSION {
        let offset = toml::from_str::<VersionOnly>(text)
            .ok()
            .and_then(|only| only.version)
            .map_or(0, |version| version.span().start);
        return Err(ConfigError::Invalid(at_offset(
            text,
            offset,
            &format!("unknown schema version {version}, this version reads {CURRENT_VERSION}"),
        )));
    }
    Ok(config)
}

/// Writes text from the in-app editor: refused unless [`validate_text`] accepts it, then written
/// through a temporary file and a rename, so the file is never left half written.
///
/// # Errors
/// Returns [`ConfigError::Invalid`] for text the schema refuses, or the I/O error.
pub fn save_text(path: &Path, text: &str) -> Result<(), ConfigError> {
    validate_text(text)?;
    write_atomic(path, text)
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
            raw: DocumentMut::new(),
            known: DocumentMut::new(),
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
                self.known = known_document(&config)?;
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
        let after = known_document(&self.config)?;
        drop_migrated_keys(&mut self.raw);
        merge_tables(
            self.raw.as_table_mut(),
            Some(self.known.as_table()),
            after.as_table(),
        );
        write_atomic(&self.config_path(), &self.raw.to_string())?;
        self.known = after;
        let local = toml::to_string_pretty(&self.local)
            .map_err(|error| ConfigError::Serialize(error.to_string()))?;
        write_atomic(&self.dir.join(LOCAL_FILE), &local)
    }

    /// Reloads the configuration file. On error the last valid configuration stays active.
    ///
    /// # Errors
    /// Returns [`ConfigError::Invalid`] if the file cannot be parsed.
    pub fn reload(&mut self) -> Result<(), ConfigError> {
        let text = match fs::read_to_string(self.config_path()) {
            Ok(text) => text,
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    self.protected = Some(format!("it cannot be read: {error}"));
                }
                return Err(error.into());
            }
        };
        match parse_config(&text) {
            Ok((config, raw, version)) => {
                self.known = known_document(&config)?;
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
