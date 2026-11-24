//! Encrypted secret storage.
//!
//! File layout, little endian: magic (8), version (1), Argon2id memory, iterations and parallelism
//! (4 each), salt (16), nonce (24), then XChaCha20-Poly1305 ciphertext. The whole header is
//! authenticated, so changing any byte makes decryption fail. Approved by the owner on 2026-11-24.

use argon2::{Algorithm, Argon2, Params, Version};
use chacha20poly1305::aead::{Aead, KeyInit, Payload};
use chacha20poly1305::{Key, XChaCha20Poly1305, XNonce};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use thiserror::Error;
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"DTVAULT\0";
const FORMAT_VERSION: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 24;
const SALT_AT: usize = 21;
const NONCE_AT: usize = SALT_AT + SALT_LEN;
const HEADER_LEN: usize = NONCE_AT + NONCE_LEN;
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const MAX_ITERATIONS: u32 = 16;
const MAX_PARALLELISM: u32 = 8;

static NEXT_TEMP: AtomicU64 = AtomicU64::new(0);

type SecretKey = Zeroizing<[u8; 32]>;

/// Vault failure. Messages never contain secret material.
#[derive(Debug, Error)]
pub enum VaultError {
    #[error("vault I/O failed: {0}")]
    Io(#[from] std::io::Error),
    #[error("a vault already exists at this path")]
    AlreadyExists,
    #[error("wrong passphrase, or the vault was modified")]
    Decrypt,
    #[error("the vault file is damaged: {0}")]
    Corrupt(&'static str),
    #[error("the vault was written by a newer version (format {0})")]
    NewerVersion(u8),
    #[error("cryptographic operation failed")]
    Crypto,
}

/// Argon2id cost.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KdfParams {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl KdfParams {
    /// Cost for new vaults, chosen to stay usable on a low-power laptop.
    pub const DEFAULT: Self = Self {
        memory_kib: 64 * 1024,
        iterations: 3,
        parallelism: 1,
    };

    const fn is_acceptable(self) -> bool {
        self.parallelism >= 1
            && self.parallelism <= MAX_PARALLELISM
            && self.iterations >= 1
            && self.iterations <= MAX_ITERATIONS
            && self.memory_kib >= 8 * self.parallelism
            && self.memory_kib <= MAX_MEMORY_KIB
    }
}

fn derive_key(
    passphrase: &str,
    salt: &[u8; SALT_LEN],
    kdf: KdfParams,
) -> Result<SecretKey, VaultError> {
    let params = Params::new(kdf.memory_kib, kdf.iterations, kdf.parallelism, Some(32))
        .map_err(|_| VaultError::Crypto)?;
    let mut key = Zeroizing::new([0; 32]);
    Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
        .hash_password_into(passphrase.as_bytes(), salt, key.as_mut())
        .map_err(|_| VaultError::Crypto)?;
    Ok(key)
}

fn random<const N: usize>() -> Result<[u8; N], VaultError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| VaultError::Crypto)?;
    Ok(bytes)
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, VaultError> {
    let field = bytes
        .get(at..at + 4)
        .ok_or(VaultError::Corrupt("truncated"))?;
    let field: [u8; 4] = field
        .try_into()
        .map_err(|_| VaultError::Corrupt("truncated"))?;
    Ok(u32::from_le_bytes(field))
}

fn encode(entries: &BTreeMap<String, Zeroizing<String>>) -> Result<Zeroizing<Vec<u8>>, VaultError> {
    let size = 4 + entries
        .iter()
        .map(|(key, value)| 8 + key.len() + value.len())
        .sum::<usize>();
    let mut out = Zeroizing::new(Vec::with_capacity(size));
    let length =
        |value: usize| u32::try_from(value).map_err(|_| VaultError::Corrupt("entry too large"));
    out.extend_from_slice(&length(entries.len())?.to_le_bytes());
    for (key, value) in entries {
        out.extend_from_slice(&length(key.len())?.to_le_bytes());
        out.extend_from_slice(key.as_bytes());
        out.extend_from_slice(&length(value.len())?.to_le_bytes());
        out.extend_from_slice(value.as_bytes());
    }
    Ok(out)
}

fn read_text(bytes: &[u8], at: &mut usize) -> Result<Zeroizing<String>, VaultError> {
    let length = read_u32(bytes, *at)? as usize;
    *at += 4;
    let end = at
        .checked_add(length)
        .ok_or(VaultError::Corrupt("bad length"))?;
    let field = bytes
        .get(*at..end)
        .ok_or(VaultError::Corrupt("bad length"))?;
    *at = end;
    let text = std::str::from_utf8(field).map_err(|_| VaultError::Corrupt("bad text"))?;
    Ok(Zeroizing::new(text.to_owned()))
}

fn decode(bytes: &[u8]) -> Result<BTreeMap<String, Zeroizing<String>>, VaultError> {
    let count = read_u32(bytes, 0)?;
    let mut at = 4;
    let mut entries = BTreeMap::new();
    for _ in 0..count {
        let key = read_text(bytes, &mut at)?;
        let value = read_text(bytes, &mut at)?;
        entries.insert((*key).clone(), value);
    }
    if at != bytes.len() {
        return Err(VaultError::Corrupt("trailing data"));
    }
    Ok(entries)
}

fn write_private(path: &Path, bytes: &[u8]) -> Result<(), VaultError> {
    let serial = NEXT_TEMP.fetch_add(1, Ordering::Relaxed);
    let temp = path.with_extension(format!("tmp{}-{serial}", std::process::id()));
    let result = (|| {
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        {
            use std::os::unix::fs::OpenOptionsExt;
            options.mode(0o600);
        }
        let mut file = options.open(&temp)?;
        file.write_all(bytes)?;
        file.sync_all()?;
        fs::rename(&temp, path)
    })();
    if result.is_err() {
        let _ = fs::remove_file(&temp);
    }
    result.map_err(VaultError::from)
}

/// An unlocked vault.
pub struct Vault {
    path: PathBuf,
    kdf: KdfParams,
    salt: [u8; SALT_LEN],
    key: SecretKey,
    entries: BTreeMap<String, Zeroizing<String>>,
}

impl std::fmt::Debug for Vault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("Vault")
            .field("entries", &self.entries.len())
            .finish_non_exhaustive()
    }
}

impl Vault {
    /// Prepares a new empty vault. Nothing is written until [`Vault::save`].
    ///
    /// # Errors
    /// Fails if a file already exists at `path` or the key cannot be derived.
    pub fn create(path: &Path, passphrase: &str, kdf: KdfParams) -> Result<Self, VaultError> {
        if path.exists() {
            return Err(VaultError::AlreadyExists);
        }
        if !kdf.is_acceptable() {
            return Err(VaultError::Crypto);
        }
        let salt = random()?;
        let key = derive_key(passphrase, &salt, kdf)?;
        Ok(Self {
            path: path.to_path_buf(),
            kdf,
            salt,
            key,
            entries: BTreeMap::new(),
        })
    }

    /// Opens and decrypts a vault. The file is never modified.
    ///
    /// # Errors
    /// Fails on a wrong passphrase, a damaged file or a newer format.
    pub fn open(path: &Path, passphrase: &str) -> Result<Self, VaultError> {
        let bytes = fs::read(path)?;
        let header = bytes
            .get(..HEADER_LEN)
            .ok_or(VaultError::Corrupt("truncated"))?;
        if &header[..MAGIC.len()] != MAGIC {
            return Err(VaultError::Corrupt("not a vault"));
        }
        match header[MAGIC.len()] {
            FORMAT_VERSION => {}
            0 => return Err(VaultError::Corrupt("bad version")),
            newer => return Err(VaultError::NewerVersion(newer)),
        }
        let kdf = KdfParams {
            memory_kib: read_u32(header, 9)?,
            iterations: read_u32(header, 13)?,
            parallelism: read_u32(header, 17)?,
        };
        if !kdf.is_acceptable() {
            return Err(VaultError::Corrupt("unacceptable key derivation settings"));
        }
        let salt: [u8; SALT_LEN] = header[SALT_AT..NONCE_AT]
            .try_into()
            .map_err(|_| VaultError::Corrupt("truncated"))?;
        let key = derive_key(passphrase, &salt, kdf)?;
        let cipher =
            XChaCha20Poly1305::new(<&Key>::try_from(&key[..]).map_err(|_| VaultError::Crypto)?);
        let nonce = <&XNonce>::try_from(&header[NONCE_AT..HEADER_LEN])
            .map_err(|_| VaultError::Corrupt("bad nonce"))?;
        let plain = cipher
            .decrypt(
                nonce,
                Payload {
                    msg: &bytes[HEADER_LEN..],
                    aad: header,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| VaultError::Decrypt)?;
        let entries = decode(&plain)?;
        Ok(Self {
            path: path.to_path_buf(),
            kdf,
            salt,
            key,
            entries,
        })
    }

    /// Encrypts with a fresh nonce and replaces the file atomically.
    ///
    /// # Errors
    /// Fails if encryption or writing fails. The previous file then stays intact.
    pub fn save(&self) -> Result<(), VaultError> {
        let nonce: [u8; NONCE_LEN] = random()?;
        let mut out = Vec::with_capacity(HEADER_LEN + 256);
        out.extend_from_slice(MAGIC);
        out.push(FORMAT_VERSION);
        out.extend_from_slice(&self.kdf.memory_kib.to_le_bytes());
        out.extend_from_slice(&self.kdf.iterations.to_le_bytes());
        out.extend_from_slice(&self.kdf.parallelism.to_le_bytes());
        out.extend_from_slice(&self.salt);
        out.extend_from_slice(&nonce);
        let plain = encode(&self.entries)?;
        let cipher = XChaCha20Poly1305::new(
            <&Key>::try_from(&self.key[..]).map_err(|_| VaultError::Crypto)?,
        );
        let sealed = cipher
            .encrypt(
                <&XNonce>::try_from(&nonce[..]).map_err(|_| VaultError::Crypto)?,
                Payload {
                    msg: plain.as_slice(),
                    aad: &out,
                },
            )
            .map_err(|_| VaultError::Crypto)?;
        out.extend_from_slice(&sealed);
        write_private(&self.path, &out)
    }

    /// Reads a secret.
    #[must_use]
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(|value| value.as_str())
    }

    /// Stores a secret in memory until [`Vault::save`].
    pub fn set(&mut self, key: &str, value: &str) {
        self.entries
            .insert(key.to_owned(), Zeroizing::new(value.to_owned()));
    }

    /// Removes a secret. Returns whether it existed.
    pub fn remove(&mut self, key: &str) -> bool {
        self.entries.remove(key).is_some()
    }

    /// Secret names, sorted.
    #[must_use]
    pub fn keys(&self) -> Vec<&str> {
        self.entries.keys().map(String::as_str).collect()
    }

    /// Re-keys the vault with a new salt. Takes effect at the next [`Vault::save`].
    ///
    /// # Errors
    /// Fails if the key cannot be derived.
    pub fn change_passphrase(&mut self, passphrase: &str) -> Result<(), VaultError> {
        let salt = random()?;
        self.key = derive_key(passphrase, &salt, self.kdf)?;
        self.salt = salt;
        Ok(())
    }
}
