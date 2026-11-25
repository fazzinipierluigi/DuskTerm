//! Trusted server keys, one `host:port fingerprint` per line.

use dt_config::{ConfigError, write_atomic};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};

/// How a server key compares with the stored one.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostKeyStatus {
    Known,
    Unknown,
    Changed,
}

/// Store of trusted host keys.
#[derive(Clone, Debug, Default)]
pub struct KnownHosts {
    path: Option<PathBuf>,
    entries: BTreeMap<String, String>,
    /// Tabby's `ssh.verifyHostKeys` turned off: every server key is accepted.
    accept_any: bool,
}

fn entry(host: &str, port: u16) -> String {
    format!("{}:{port}", host.to_ascii_lowercase())
}

impl KnownHosts {
    /// A store that is not saved.
    #[must_use]
    pub fn in_memory() -> Self {
        Self::default()
    }

    /// A store that accepts every server key, for Tabby's "Verify host keys" turned off.
    #[must_use]
    pub fn accept_any() -> Self {
        Self {
            accept_any: true,
            ..Self::default()
        }
    }

    /// Whether every server key is accepted.
    #[must_use]
    pub fn accepts_any(&self) -> bool {
        self.accept_any
    }

    /// Loads a store. A missing file is an empty store.
    ///
    /// # Errors
    /// Returns an error if the file exists but cannot be read.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        let text = match std::fs::read_to_string(path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let entries = text
            .lines()
            .filter_map(|line| line.split_once(' '))
            .map(|(host, fingerprint)| (host.to_owned(), fingerprint.trim().to_owned()))
            .collect();
        Ok(Self {
            path: Some(path.to_path_buf()),
            entries,
            accept_any: false,
        })
    }

    /// The stored fingerprint of a server.
    #[must_use]
    pub fn fingerprint(&self, host: &str, port: u16) -> Option<&str> {
        self.entries.get(&entry(host, port)).map(String::as_str)
    }

    /// Compares a fingerprint with the store.
    #[must_use]
    pub fn status(&self, host: &str, port: u16, fingerprint: &str) -> HostKeyStatus {
        match self.fingerprint(host, port) {
            None => HostKeyStatus::Unknown,
            Some(stored) if stored == fingerprint => HostKeyStatus::Known,
            Some(_) => HostKeyStatus::Changed,
        }
    }

    /// Trusts a new server key. A different stored key is never replaced.
    ///
    /// # Errors
    /// Returns an error if the server already has another key, or saving fails.
    pub fn trust(&mut self, host: &str, port: u16, fingerprint: &str) -> Result<(), ConfigError> {
        if self.status(host, port, fingerprint) == HostKeyStatus::Changed {
            return Err(ConfigError::ReadOnly(
                "this server already has a different trusted key".to_owned(),
            ));
        }
        self.entries
            .insert(entry(host, port), fingerprint.to_owned());
        if let Some(path) = &self.path {
            let mut text = String::new();
            for (host, fingerprint) in &self.entries {
                text.push_str(host);
                text.push(' ');
                text.push_str(fingerprint);
                text.push('\n');
            }
            write_atomic(path, &text)?;
        }
        Ok(())
    }
}
