//! Trusted server keys in the OpenSSH `known_hosts` format (`sshd(8)`, "`SSH_KNOWN_HOSTS` FILE
//! FORMAT"): `[marker] hosts keytype base64 [comment]`, with comma-separated host patterns,
//! `[host]:port` for other ports, `|1|` hashed names, `@revoked` and `@cert-authority`.
//!
//! `DuskTerm` writes its own file and reads the user's `~/.ssh/known_hosts` beside it, never
//! writing there. A server may have one key per algorithm, as Tabby and OpenSSH keep them.
//!
//! Lines written by earlier versions and by the Tabby import hold only a fingerprint,
//! `host:port SHA256:… [algorithm]`; one without an algorithm stands for a key of any
//! algorithm. They stay valid and become full OpenSSH lines on the first connection whose key
//! matches them.

use data_encoding::{BASE64, BASE64_NOPAD};
use dt_config::{ConfigError, write_atomic};
use hmac::{Hmac, KeyInit, Mac};
use sha1::Sha1;
use sha2::{Digest, Sha256};
use std::path::{Path, PathBuf};

/// How a server key compares with the stored ones.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum HostKeyStatus {
    Known,
    Unknown,
    Changed,
    /// The key is marked `@revoked`: it is never accepted nor offered for trust.
    Revoked,
}

/// A server key as the connection saw it.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct HostKey {
    /// The key's algorithm, such as `ssh-ed25519` or `ecdsa-sha2-nistp256`.
    pub algorithm: String,
    /// `SHA256:` and the unpadded base64 digest, as OpenSSH prints it.
    pub fingerprint: String,
    /// The key blob in base64, as an OpenSSH `known_hosts` line holds it. `None` when only the
    /// fingerprint is known, as for keys imported from Tabby.
    pub public_key: Option<String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Stored {
    /// `None` for a fingerprint-only line written before keys were kept per algorithm.
    algorithm: Option<String>,
    fingerprint: String,
}

#[derive(Clone, Debug, Eq, PartialEq)]
enum Hosts {
    /// A fingerprint-only line's `host:port`, lowercase.
    Legacy(String),
    /// An OpenSSH line's comma-separated host patterns.
    Patterns(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
struct Line {
    hosts: Hosts,
    revoked: bool,
    key: Stored,
}

/// A line of the own file, kept as written so a save changes only what it must.
#[derive(Clone, Debug)]
struct OwnLine {
    text: String,
    /// `None` for comments, blank lines and lines that cannot be read.
    line: Option<Line>,
}

/// Store of trusted host keys.
#[derive(Clone, Debug, Default)]
pub struct KnownHosts {
    path: Option<PathBuf>,
    own: Vec<OwnLine>,
    /// Lines of the user's `~/.ssh/known_hosts`, read only.
    user: Vec<Line>,
    /// Tabby's `ssh.verifyHostKeys` turned off: every server key is accepted.
    accept_any: bool,
}

fn entry(host: &str, port: u16) -> String {
    format!("{}:{port}", host.to_ascii_lowercase())
}

/// The host name OpenSSH matches and hashes: `host` on port 22, else `[host]:port`.
fn host_name(host: &str, port: u16) -> String {
    let host = host.to_ascii_lowercase();
    if port == 22 {
        host
    } else {
        format!("[{host}]:{port}")
    }
}

/// The algorithm a key is stored under: an RSA key is the same key whichever hash signs with it.
#[must_use]
pub fn key_family(algorithm: &str) -> &str {
    match algorithm {
        "rsa-sha2-256" | "rsa-sha2-512" => "ssh-rsa",
        other => other,
    }
}

/// `*` matches any run of characters and `?` any one, as in OpenSSH host patterns.
fn glob(pattern: &[u8], name: &[u8]) -> bool {
    let (mut p, mut n) = (0, 0);
    let mut star: Option<(usize, usize)> = None;
    while n < name.len() {
        match pattern.get(p) {
            Some(b'*') => {
                star = Some((p, n));
                p += 1;
            }
            Some(&c) if c == b'?' || c == name[n] => {
                p += 1;
                n += 1;
            }
            _ => match star {
                Some((sp, sn)) => {
                    p = sp + 1;
                    n = sn + 1;
                    star = Some((sp, sn + 1));
                }
                None => return false,
            },
        }
    }
    pattern[p..].iter().all(|&c| c == b'*')
}

/// Whether a `|1|salt|hash` entry is the HMAC-SHA1 of `name` keyed by the salt.
fn hashed_matches(entry: &str, name: &str) -> bool {
    let mut parts = entry.split('|').skip(2);
    let (Some(salt), Some(hash)) = (parts.next(), parts.next()) else {
        return false;
    };
    let (Ok(salt), Ok(hash)) = (
        BASE64.decode(salt.as_bytes()),
        BASE64.decode(hash.as_bytes()),
    ) else {
        return false;
    };
    Hmac::<Sha1>::new_from_slice(&salt).is_ok_and(|mac| {
        mac.chain_update(name.as_bytes())
            .verify_slice(&hash)
            .is_ok()
    })
}

impl Hosts {
    fn matches(&self, host: &str, port: u16) -> bool {
        match self {
            Self::Legacy(stored) => *stored == entry(host, port),
            Self::Patterns(patterns) => {
                let name = host_name(host, port);
                let mut matched = false;
                for pattern in patterns.split(',') {
                    if pattern.starts_with("|1|") {
                        matched |= hashed_matches(pattern, &name);
                        continue;
                    }
                    let (negated, pattern) = match pattern.strip_prefix('!') {
                        Some(rest) => (true, rest),
                        None => (false, pattern),
                    };
                    if glob(pattern.to_ascii_lowercase().as_bytes(), name.as_bytes()) {
                        if negated {
                            return false;
                        }
                        matched = true;
                    }
                }
                matched
            }
        }
    }
}

/// The fingerprint of a base64 key blob, as OpenSSH prints it.
fn blob_fingerprint(blob: &str) -> Option<String> {
    let bytes = BASE64.decode(blob.as_bytes()).ok()?;
    Some(format!(
        "SHA256:{}",
        BASE64_NOPAD.encode(&Sha256::digest(&bytes))
    ))
}

/// Reads one line. Comments, `@cert-authority` lines (a CA is not trusted on its own) and
/// lines that cannot be read are `None`.
fn parse_line(text: &str) -> Option<Line> {
    let text = text.trim();
    if text.is_empty() || text.starts_with('#') {
        return None;
    }
    let mut fields = text.split_whitespace();
    let mut hosts = fields.next()?;
    let mut revoked = false;
    if let Some(marker) = hosts.strip_prefix('@') {
        match marker {
            "revoked" => revoked = true,
            _ => return None,
        }
        hosts = fields.next()?;
    }
    let kind = fields.next()?;
    if !revoked && kind.starts_with("SHA256:") {
        return Some(Line {
            hosts: Hosts::Legacy(hosts.to_ascii_lowercase()),
            revoked,
            key: Stored {
                algorithm: fields
                    .next()
                    .map(|algorithm| key_family(algorithm).to_owned()),
                fingerprint: kind.to_owned(),
            },
        });
    }
    let fingerprint = blob_fingerprint(fields.next()?)?;
    Some(Line {
        hosts: Hosts::Patterns(hosts.to_owned()),
        revoked,
        key: Stored {
            algorithm: Some(key_family(kind).to_owned()),
            fingerprint,
        },
    })
}

/// The OpenSSH line for a key, or the fingerprint-only line when its blob is not known.
fn render(host: &str, port: u16, key: &HostKey) -> String {
    let family = key_family(&key.algorithm);
    match &key.public_key {
        Some(blob) => format!("{} {family} {blob}", host_name(host, port)),
        None => format!("{} {} {family}", entry(host, port), key.fingerprint),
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

    /// Loads the own store only. A missing file is an empty store.
    ///
    /// # Errors
    /// Returns an error if the file exists but cannot be read.
    pub fn load(path: &Path) -> std::io::Result<Self> {
        Self::load_with_user(path, None)
    }

    /// Loads the own store, which trusted keys are saved to, and the user's OpenSSH file
    /// beside it, which is only read. A missing file is empty; a user file that cannot be
    /// read is skipped, and so are its lines that cannot be read. For the same server and
    /// algorithm, the own file's keys win over the user file's.
    ///
    /// # Errors
    /// Returns an error if the own file exists but cannot be read.
    pub fn load_with_user(own: &Path, user: Option<&Path>) -> std::io::Result<Self> {
        let text = match std::fs::read_to_string(own) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(error) => return Err(error),
        };
        let own_lines = text
            .lines()
            .map(|text| OwnLine {
                text: text.to_owned(),
                line: parse_line(text),
            })
            .collect();
        let user_lines = user.map_or_else(Vec::new, |path| match std::fs::read(path) {
            Ok(bytes) => String::from_utf8_lossy(&bytes)
                .lines()
                .filter_map(parse_line)
                .collect(),
            Err(error) => {
                if error.kind() != std::io::ErrorKind::NotFound {
                    tracing::warn!(path = %path.display(), %error, "user known_hosts skipped");
                }
                Vec::new()
            }
        });
        Ok(Self {
            path: Some(own.to_path_buf()),
            own: own_lines,
            user: user_lines,
            accept_any: false,
        })
    }

    fn own_lines(&self) -> impl Iterator<Item = &Line> {
        self.own.iter().filter_map(|own| own.line.as_ref())
    }

    /// Whether a fingerprint is marked `@revoked` for the server in either file.
    fn revoked(&self, host: &str, port: u16, fingerprint: &str) -> bool {
        self.own_lines().chain(&self.user).any(|line| {
            line.revoked && line.key.fingerprint == fingerprint && line.hosts.matches(host, port)
        })
    }

    /// The trusted keys of a server: the own file's, then the user file's of the algorithms
    /// the own file has no key for.
    fn keys(&self, host: &str, port: u16) -> Vec<&Stored> {
        let own: Vec<&Stored> = self
            .own_lines()
            .filter(|line| !line.revoked && line.hosts.matches(host, port))
            .map(|line| &line.key)
            .collect();
        let user = self
            .user
            .iter()
            .filter(|line| !line.revoked && line.hosts.matches(host, port))
            .map(|line| &line.key)
            .filter(|key| {
                !own.iter()
                    .any(|mine| mine.algorithm.is_some() && mine.algorithm == key.algorithm)
            });
        let mut keys = own.clone();
        for key in user {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
        keys
    }

    /// The algorithms of the keys stored for a server, so the connection can ask for them first.
    #[must_use]
    pub fn algorithms(&self, host: &str, port: u16) -> Vec<&str> {
        let mut algorithms: Vec<&str> = Vec::new();
        for stored in self.keys(host, port) {
            if let Some(algorithm) = stored.algorithm.as_deref()
                && !algorithms.contains(&algorithm)
            {
                algorithms.push(algorithm);
            }
        }
        algorithms
    }

    /// Compares a fingerprint with the store, whatever its algorithm.
    #[must_use]
    pub fn status(&self, host: &str, port: u16, fingerprint: &str) -> HostKeyStatus {
        if self.revoked(host, port, fingerprint) {
            return HostKeyStatus::Revoked;
        }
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
        if self.revoked(host, port, &key.fingerprint) {
            HostKeyStatus::Revoked
        } else if self.conflicting(host, port, key).is_some() {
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

    /// The stored fingerprint a key contradicts, in either file: another key of its
    /// algorithm, or a key stored without one.
    #[must_use]
    pub fn conflicting(&self, host: &str, port: u16, key: &HostKey) -> Option<&str> {
        self.conflicting_key(host, port, key)
            .map(|stored| stored.fingerprint.as_str())
    }

    /// Whether the key a server's key contradicts ([`Self::conflicting`]) comes from the
    /// user's `~/.ssh/known_hosts`, which `DuskTerm` never edits: the user removes it there.
    #[must_use]
    pub fn conflict_in_user_file(&self, host: &str, port: u16, key: &HostKey) -> bool {
        self.conflicting_key(host, port, key).is_some_and(|stored| {
            self.user
                .iter()
                .any(|line| std::ptr::eq(&raw const line.key, stored))
        })
    }

    fn conflicting_key(&self, host: &str, port: u16, key: &HostKey) -> Option<&Stored> {
        let keys = self.keys(host, port);
        if keys
            .iter()
            .any(|stored| stored.fingerprint == key.fingerprint)
        {
            return None;
        }
        let family = key_family(&key.algorithm);
        keys.into_iter().find(|stored| {
            stored
                .algorithm
                .as_deref()
                .is_none_or(|stored| stored == family)
        })
    }

    /// Trusts a new server key of any algorithm, kept as a fingerprint-only line. A different
    /// stored key is never replaced.
    ///
    /// # Errors
    /// Returns an error if the server already has another key, the key is revoked, or saving
    /// fails.
    pub fn trust(&mut self, host: &str, port: u16, fingerprint: &str) -> Result<(), ConfigError> {
        match self.status(host, port, fingerprint) {
            HostKeyStatus::Known => Ok(()),
            HostKeyStatus::Changed => Err(Self::refused()),
            HostKeyStatus::Revoked => Err(Self::revoked_error()),
            HostKeyStatus::Unknown => {
                let text = format!("{} {fingerprint}", entry(host, port));
                let line = parse_line(&text);
                self.push(text, line)
            }
        }
    }

    /// Trusts a new server key, kept with its algorithm, as an OpenSSH line when its blob is
    /// known. A different stored key of the same algorithm is never replaced; a key of another
    /// algorithm is added beside it. A known key that the own file holds only as a fingerprint
    /// is rewritten as a full OpenSSH line.
    ///
    /// # Errors
    /// Returns an error if the server already has another key of this algorithm, the key is
    /// revoked, or saving fails.
    pub fn trust_key(&mut self, host: &str, port: u16, key: &HostKey) -> Result<(), ConfigError> {
        match self.status_of(host, port, key) {
            HostKeyStatus::Known => self.upgrade(host, port, key),
            HostKeyStatus::Changed => Err(Self::refused()),
            HostKeyStatus::Revoked => Err(Self::revoked_error()),
            HostKeyStatus::Unknown => {
                let (text, line) = Self::checked_line(host, port, key)?;
                self.push(text, Some(line))
            }
        }
    }

    fn refused() -> ConfigError {
        ConfigError::ReadOnly("this server already has a different trusted key".to_owned())
    }

    fn revoked_error() -> ConfigError {
        ConfigError::ReadOnly("this server key is revoked".to_owned())
    }

    fn mismatch_error() -> ConfigError {
        ConfigError::ReadOnly("the server key does not match its fingerprint".to_owned())
    }

    /// The line a key is stored as, read back so a blob that does not decode, or that is not
    /// the key whose fingerprint was approved, is refused instead of stored.
    fn checked_line(host: &str, port: u16, key: &HostKey) -> Result<(String, Line), ConfigError> {
        let text = render(host, port, key);
        let line = parse_line(&text)
            .filter(|line| line.key.fingerprint == key.fingerprint)
            .ok_or_else(Self::mismatch_error)?;
        Ok((text, line))
    }

    /// Rewrites the own file's fingerprint-only line of a matching key as an OpenSSH line.
    fn upgrade(&mut self, host: &str, port: u16, key: &HostKey) -> Result<(), ConfigError> {
        if key.public_key.is_none() {
            return Ok(());
        }
        let (text, line) = Self::checked_line(host, port, key)?;
        let Some(own) = self.own.iter_mut().find(|own| {
            own.line.as_ref().is_some_and(|line| {
                matches!(line.hosts, Hosts::Legacy(_))
                    && line.key.fingerprint == key.fingerprint
                    && line.hosts.matches(host, port)
            })
        }) else {
            return Ok(());
        };
        *own = OwnLine {
            text,
            line: Some(line),
        };
        self.save()
    }

    fn push(&mut self, text: String, line: Option<Line>) -> Result<(), ConfigError> {
        self.own.push(OwnLine { text, line });
        self.save()
    }

    fn save(&self) -> Result<(), ConfigError> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let mut text = String::new();
        for own in &self.own {
            text.push_str(&own.text);
            text.push('\n');
        }
        write_atomic(path, &text)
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
            public_key: None,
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
