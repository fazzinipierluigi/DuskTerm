//! Trusted server keys, one `host:port fingerprint algorithm` per line. A server may have one
//! key per algorithm, as Tabby and OpenSSH keep them. Lines without an algorithm, written by
//! earlier versions, stand for a key of any algorithm.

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

/// A server key as the connection saw it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostKey {
    /// The key's algorithm, such as `ssh-ed25519` or `ecdsa-sha2-nistp256`.
    pub algorithm: String,
    /// `SHA256:` and the unpadded base64 digest, as OpenSSH prints it.
    pub fingerprint: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Stored {
    /// `None` for a line written before keys were kept per algorithm.
    algorithm: Option<String>,
    fingerprint: String,
}

/// Store of trusted host keys.
#[derive(Clone, Debug, Default)]
pub struct KnownHosts {
    path: Option<PathBuf>,
    entries: BTreeMap<String, Vec<Stored>>,
    /// Tabby's `ssh.verifyHostKeys` turned off: every server key is accepted.
    accept_any: bool,
}

fn entry(host: &str, port: u16) -> String {
    format!("{}:{port}", host.to_ascii_lowercase())
}

/// The algorithm a key is stored under: an RSA key is the same key whichever hash signs with it.
#[must_use]
pub fn key_family(algorithm: &str) -> &str {
    match algorithm {
        "rsa-sha2-256" | "rsa-sha2-512" => "ssh-rsa",
        other => other,
    }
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
        let mut entries: BTreeMap<String, Vec<Stored>> = BTreeMap::new();
        for line in text.lines() {
            let mut fields = line.split_whitespace();
            let (Some(host), Some(fingerprint)) = (fields.next(), fields.next()) else {
                continue;
            };
            let stored = Stored {
                algorithm: fields
                    .next()
                    .map(|algorithm| key_family(algorithm).to_owned()),
                fingerprint: fingerprint.to_owned(),
            };
            let keys = entries.entry(host.to_owned()).or_default();
            if !keys.contains(&stored) {
                keys.push(stored);
            }
        }
        Ok(Self {
            path: Some(path.to_path_buf()),
            entries,
            accept_any: false,
        })
    }

    fn keys(&self, host: &str, port: u16) -> &[Stored] {
        self.entries
            .get(&entry(host, port))
            .map_or(&[], Vec::as_slice)
    }

    /// The algorithms of the keys stored for a server, so the connection can ask for them first.
    #[must_use]
    pub fn algorithms(&self, host: &str, port: u16) -> Vec<&str> {
        self.keys(host, port)
            .iter()
            .filter_map(|stored| stored.algorithm.as_deref())
            .collect()
    }

    /// Compares a fingerprint with the store, whatever its algorithm.
    #[must_use]
    pub fn status(&self, host: &str, port: u16, fingerprint: &str) -> HostKeyStatus {
        let keys = self.keys(host, port);
        if keys.is_empty() {
            HostKeyStatus::Unknown
        } else if keys.iter().any(|stored| stored.fingerprint == fingerprint) {
            HostKeyStatus::Known
        } else {
            HostKeyStatus::Changed
        }
    }

    /// Compares a key with the store. A key of an algorithm the store has no key for is
    /// unknown, not changed, as OpenSSH and Tabby treat it.
    #[must_use]
    pub fn status_of(&self, host: &str, port: u16, key: &HostKey) -> HostKeyStatus {
        if self.conflicting(host, port, key).is_some() {
            HostKeyStatus::Changed
        } else if self
            .keys(host, port)
            .iter()
            .any(|stored| stored.fingerprint == key.fingerprint)
        {
            HostKeyStatus::Known
        } else {
            HostKeyStatus::Unknown
        }
    }

    /// The stored fingerprint a key contradicts: another key of its algorithm, or a key stored
    /// without one.
    #[must_use]
    pub fn conflicting(&self, host: &str, port: u16, key: &HostKey) -> Option<&str> {
        let keys = self.keys(host, port);
        if keys
            .iter()
            .any(|stored| stored.fingerprint == key.fingerprint)
        {
            return None;
        }
        let family = key_family(&key.algorithm);
        keys.iter()
            .find(|stored| {
                stored
                    .algorithm
                    .as_deref()
                    .is_none_or(|stored| stored == family)
            })
            .map(|stored| stored.fingerprint.as_str())
    }

    /// Trusts a new server key of any algorithm. A different stored key is never replaced.
    ///
    /// # Errors
    /// Returns an error if the server already has another key, or saving fails.
    pub fn trust(&mut self, host: &str, port: u16, fingerprint: &str) -> Result<(), ConfigError> {
        match self.status(host, port, fingerprint) {
            HostKeyStatus::Known => Ok(()),
            HostKeyStatus::Changed => Err(Self::refused()),
            HostKeyStatus::Unknown => self.add(
                host,
                port,
                Stored {
                    algorithm: None,
                    fingerprint: fingerprint.to_owned(),
                },
            ),
        }
    }

    /// Trusts a new server key, kept with its algorithm. A different stored key of the same
    /// algorithm is never replaced; a key of another algorithm is added beside it.
    ///
    /// # Errors
    /// Returns an error if the server already has another key of this algorithm, or saving fails.
    pub fn trust_key(&mut self, host: &str, port: u16, key: &HostKey) -> Result<(), ConfigError> {
        match self.status_of(host, port, key) {
            HostKeyStatus::Known => Ok(()),
            HostKeyStatus::Changed => Err(Self::refused()),
            HostKeyStatus::Unknown => self.add(
                host,
                port,
                Stored {
                    algorithm: Some(key_family(&key.algorithm).to_owned()),
                    fingerprint: key.fingerprint.clone(),
                },
            ),
        }
    }

    fn refused() -> ConfigError {
        ConfigError::ReadOnly("this server already has a different trusted key".to_owned())
    }

    fn add(&mut self, host: &str, port: u16, stored: Stored) -> Result<(), ConfigError> {
        self.entries
            .entry(entry(host, port))
            .or_default()
            .push(stored);
        if let Some(path) = &self.path {
            let mut text = String::new();
            for (host, keys) in &self.entries {
                for stored in keys {
                    text.push_str(host);
                    text.push(' ');
                    text.push_str(&stored.fingerprint);
                    if let Some(algorithm) = &stored.algorithm {
                        text.push(' ');
                        text.push_str(algorithm);
                    }
                    text.push('\n');
                }
            }
            write_atomic(path, &text)?;
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    fn store_path(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("dt-known-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir.join("known_hosts")
    }

    fn key(algorithm: &str, fingerprint: &str) -> HostKey {
        HostKey {
            algorithm: algorithm.to_owned(),
            fingerprint: fingerprint.to_owned(),
        }
    }

    #[test]
    fn one_key_per_algorithm_is_kept() {
        let path = store_path("per-algorithm");
        let mut known = KnownHosts::load(&path).unwrap();
        let ecdsa = key("ecdsa-sha2-nistp256", "SHA256:ecdsa");
        let ed25519 = key("ssh-ed25519", "SHA256:ed");
        known.trust_key("Host", 22, &ecdsa).unwrap();
        known.trust_key("host", 22, &ed25519).unwrap();
        let again = KnownHosts::load(&path).unwrap();
        assert_eq!(again.status_of("host", 22, &ecdsa), HostKeyStatus::Known);
        assert_eq!(again.status_of("host", 22, &ed25519), HostKeyStatus::Known);
        assert_eq!(
            again.algorithms("host", 22),
            ["ecdsa-sha2-nistp256", "ssh-ed25519"]
        );
        // Another key of a stored algorithm is a change, and is never trusted over it.
        let forged = key("ssh-ed25519", "SHA256:forged");
        assert_eq!(again.status_of("host", 22, &forged), HostKeyStatus::Changed);
        assert_eq!(again.conflicting("host", 22, &forged), Some("SHA256:ed"));
        let mut again = again;
        assert!(again.trust_key("host", 22, &forged).is_err());
    }

    #[test]
    fn a_key_of_another_algorithm_is_unknown_not_changed() {
        let mut known = KnownHosts::in_memory();
        known
            .trust_key("host", 22, &key("ecdsa-sha2-nistp256", "SHA256:ecdsa"))
            .unwrap();
        let ed25519 = key("ssh-ed25519", "SHA256:ed");
        assert_eq!(
            known.status_of("host", 22, &ed25519),
            HostKeyStatus::Unknown
        );
        assert!(known.trust_key("host", 22, &ed25519).is_ok());
    }

    #[test]
    fn rsa_hashes_are_one_key() {
        let mut known = KnownHosts::in_memory();
        known
            .trust_key("host", 22, &key("rsa-sha2-512", "SHA256:rsa"))
            .unwrap();
        assert_eq!(
            known.status_of("host", 22, &key("ssh-rsa", "SHA256:other")),
            HostKeyStatus::Changed
        );
        assert_eq!(known.algorithms("host", 22), ["ssh-rsa"]);
    }

    #[test]
    fn lines_without_an_algorithm_still_load_and_match_any_key() {
        let path = store_path("untyped");
        std::fs::write(&path, "host:22 SHA256:old\n").unwrap();
        let mut known = KnownHosts::load(&path).unwrap();
        assert_eq!(
            known.status_of("host", 22, &key("ssh-ed25519", "SHA256:old")),
            HostKeyStatus::Known
        );
        // An untyped key could be of any algorithm, so any other key is a change.
        assert_eq!(
            known.status_of("host", 22, &key("ssh-ed25519", "SHA256:new")),
            HostKeyStatus::Changed
        );
        assert_eq!(known.status("host", 22, "SHA256:old"), HostKeyStatus::Known);
        known
            .trust_key("other", 2222, &key("ssh-ed25519", "SHA256:x"))
            .unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert_eq!(
            text,
            "host:22 SHA256:old\nother:2222 SHA256:x ssh-ed25519\n"
        );
    }
}
