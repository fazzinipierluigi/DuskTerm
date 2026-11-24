//! Reads Tabby's vault to migrate it. This format has no authentication and is never written.

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockDecryptMut, KeyIvInit};
use dt_secrets::Vault;
use serde::Deserialize;
use serde_json::Value;
use sha2::Sha512;
use thiserror::Error;
use zeroize::Zeroizing;

const ITERATIONS: u32 = 100_000;
const SALT_LEN: usize = 8;
const IV_LEN: usize = 16;
const MAX_CONTENTS: usize = 64 * 1024 * 1024;

/// Import failure. Messages never contain secrets.
#[derive(Debug, Error)]
pub enum ImportError {
    #[error("wrong vault passphrase, or the vault is damaged")]
    VaultDecrypt,
    #[error("unsupported Tabby vault version {0}")]
    VaultVersion(u32),
    #[error("the Tabby vault is damaged: {0}")]
    VaultFormat(&'static str),
    #[error("the Tabby configuration cannot be read: {0}")]
    Config(String),
}

/// The vault section of a Tabby configuration.
#[derive(Clone, Deserialize)]
pub struct StoredVault {
    pub version: u32,
    pub contents: String,
    #[serde(rename = "keySalt")]
    pub key_salt: String,
    pub iv: String,
}

struct TabbySecret {
    kind: String,
    key: Value,
    value: Zeroizing<String>,
}

/// Decrypted Tabby secrets.
pub struct TabbyVault {
    secrets: Vec<TabbySecret>,
}

impl std::fmt::Debug for TabbyVault {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("TabbyVault")
            .field("secrets", &self.secrets.len())
            .finish()
    }
}

impl TabbyVault {
    #[must_use]
    pub const fn len(&self) -> usize {
        self.secrets.len()
    }

    #[must_use]
    pub const fn is_empty(&self) -> bool {
        self.secrets.is_empty()
    }
}

fn decode_hex<const N: usize>(text: &str) -> Result<[u8; N], ImportError> {
    let invalid = ImportError::VaultFormat("bad hex field");
    if text.len() != N * 2 || !text.is_ascii() {
        return Err(invalid);
    }
    let mut out = [0; N];
    for (slot, pair) in out.iter_mut().zip(text.as_bytes().chunks(2)) {
        let pair =
            std::str::from_utf8(pair).map_err(|_| ImportError::VaultFormat("bad hex field"))?;
        *slot =
            u8::from_str_radix(pair, 16).map_err(|_| ImportError::VaultFormat("bad hex field"))?;
    }
    Ok(out)
}

/// Decrypts a Tabby vault. Either all secrets are returned or none.
///
/// # Errors
/// Fails on a wrong passphrase, a damaged vault or an unsupported version.
pub fn decrypt_vault(stored: &StoredVault, passphrase: &str) -> Result<TabbyVault, ImportError> {
    if stored.version != 1 {
        return Err(ImportError::VaultVersion(stored.version));
    }
    if stored.contents.len() > MAX_CONTENTS {
        return Err(ImportError::VaultFormat("too large"));
    }
    let salt: [u8; SALT_LEN] = decode_hex(&stored.key_salt)?;
    let iv: [u8; IV_LEN] = decode_hex(&stored.iv)?;
    let encrypted = STANDARD
        .decode(&stored.contents)
        .map_err(|_| ImportError::VaultFormat("bad base64"))?;
    let mut key = Zeroizing::new([0; 32]);
    pbkdf2::pbkdf2_hmac::<Sha512>(passphrase.as_bytes(), &salt, ITERATIONS, key.as_mut());
    let plain = cbc::Decryptor::<Aes256>::new(key.as_ref().into(), &iv.into())
        .decrypt_padded_vec_mut::<Pkcs7>(&encrypted)
        .map(Zeroizing::new)
        .map_err(|_| ImportError::VaultDecrypt)?;
    // The format has no authentication tag, so valid JSON is the only proof of a correct key.
    let parsed: Value = serde_json::from_slice(&plain).map_err(|_| ImportError::VaultDecrypt)?;
    let list = match parsed.get("secrets") {
        None | Some(Value::Null) => &[][..],
        Some(Value::Array(list)) => list.as_slice(),
        Some(_) => return Err(ImportError::VaultDecrypt),
    };
    let mut secrets = Vec::with_capacity(list.len());
    for entry in list {
        let kind = entry.get("type").and_then(Value::as_str);
        let value = entry.get("value").and_then(Value::as_str);
        let (Some(kind), Some(value)) = (kind, value) else {
            return Err(ImportError::VaultFormat("bad secret entry"));
        };
        secrets.push(TabbySecret {
            kind: kind.to_owned(),
            key: entry.get("key").cloned().unwrap_or(Value::Null),
            value: Zeroizing::new(value.to_owned()),
        });
    }
    Ok(TabbyVault { secrets })
}

fn secret_name(secret: &TabbySecret) -> String {
    let field = |name: &str| secret.key.get(name);
    if secret.kind == "ssh:password"
        && let (Some(user), Some(host), Some(port)) = (
            field("user").and_then(Value::as_str),
            field("host").and_then(Value::as_str),
            field("port"),
        )
    {
        return format!("ssh/{user}@{host}:{port}");
    }
    format!("tabby/{}/{}", secret.kind, secret.key)
}

/// How many secrets a move stored or left alone.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct MoveReport {
    pub moved: usize,
    /// Secrets already in the target, which are never overwritten.
    pub kept: usize,
}

/// Copies secrets into a `DuskTerm` vault under stable names. Existing entries are kept.
pub fn move_secrets(source: &TabbyVault, target: &mut Vault) -> MoveReport {
    let mut report = MoveReport::default();
    for secret in &source.secrets {
        let name = secret_name(secret);
        if target.get(&name).is_some() {
            report.kept += 1;
        } else {
            target.set(&name, &secret.value);
            report.moved += 1;
        }
    }
    report
}
