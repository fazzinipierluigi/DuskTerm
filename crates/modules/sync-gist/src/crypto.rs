//! End-to-end encryption: Argon2id and AES-256-GCM with an authenticated header.
//!
//! Layout, little endian: magic (8), format (1), Argon2id memory, iterations and parallelism
//! (4 each), salt (16), nonce (12), then the ciphertext. Approved by the owner on 2026-11-24.

use crate::engine::SyncError;
use aes_gcm::aead::{Aead, KeyInit, Payload};
use aes_gcm::{Aes256Gcm, Key, Nonce};
use argon2::{Algorithm, Argon2, Params, Version};
use zeroize::Zeroizing;

const MAGIC: &[u8; 8] = b"DTSYNC1\0";
const FORMAT: u8 = 1;
const SALT_LEN: usize = 16;
const NONCE_LEN: usize = 12;
const SALT_AT: usize = 21;
const NONCE_AT: usize = SALT_AT + SALT_LEN;
const HEADER_LEN: usize = NONCE_AT + NONCE_LEN;
const MAX_MEMORY_KIB: u32 = 1024 * 1024;
const MAX_ITERATIONS: u32 = 16;
const MAX_PARALLELISM: u32 = 8;

/// Argon2id cost.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct KdfCost {
    pub memory_kib: u32,
    pub iterations: u32,
    pub parallelism: u32,
}

impl KdfCost {
    /// Cost for real use.
    pub const DEFAULT: Self = Self {
        memory_kib: 64 * 1024,
        iterations: 3,
        parallelism: 1,
    };

    const fn is_acceptable(self) -> bool {
        self.memory_kib >= 8
            && self.memory_kib <= MAX_MEMORY_KIB
            && self.iterations >= 1
            && self.iterations <= MAX_ITERATIONS
            && self.parallelism >= 1
            && self.parallelism <= MAX_PARALLELISM
    }
}

/// Seals and opens sync payloads with a passphrase.
pub struct SyncCrypto {
    passphrase: Zeroizing<String>,
    cost: KdfCost,
}

impl std::fmt::Debug for SyncCrypto {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter
            .debug_struct("SyncCrypto")
            .field("cost", &self.cost)
            .finish_non_exhaustive()
    }
}

fn random<const N: usize>() -> Result<[u8; N], SyncError> {
    let mut bytes = [0; N];
    getrandom::fill(&mut bytes).map_err(|_| SyncError::Crypto)?;
    Ok(bytes)
}

fn read_u32(bytes: &[u8], at: usize) -> Result<u32, SyncError> {
    let field: [u8; 4] = bytes
        .get(at..at + 4)
        .and_then(|field| field.try_into().ok())
        .ok_or(SyncError::Corrupt("truncated"))?;
    Ok(u32::from_le_bytes(field))
}

impl SyncCrypto {
    #[must_use]
    pub fn new(passphrase: &str, cost: KdfCost) -> Self {
        Self {
            passphrase: Zeroizing::new(passphrase.to_owned()),
            cost,
        }
    }

    fn cipher(&self, salt: &[u8], cost: KdfCost) -> Result<Aes256Gcm, SyncError> {
        let params = Params::new(cost.memory_kib, cost.iterations, cost.parallelism, Some(32))
            .map_err(|_| SyncError::Crypto)?;
        let mut key = Zeroizing::new([0; 32]);
        Argon2::new(Algorithm::Argon2id, Version::V0x13, params)
            .hash_password_into(self.passphrase.as_bytes(), salt, key.as_mut())
            .map_err(|_| SyncError::Crypto)?;
        Ok(Aes256Gcm::new(
            <&Key<Aes256Gcm>>::try_from(&key[..]).map_err(|_| SyncError::Crypto)?,
        ))
    }

    /// Encrypts with a fresh salt and nonce.
    ///
    /// # Errors
    /// Fails if the key cannot be derived or encryption fails.
    pub fn seal(&self, plain: &[u8]) -> Result<Vec<u8>, SyncError> {
        let (salt, nonce): ([u8; SALT_LEN], [u8; NONCE_LEN]) = (random()?, random()?);
        let mut out = Vec::with_capacity(HEADER_LEN + plain.len() + 16);
        out.extend_from_slice(MAGIC);
        out.push(FORMAT);
        out.extend_from_slice(&self.cost.memory_kib.to_le_bytes());
        out.extend_from_slice(&self.cost.iterations.to_le_bytes());
        out.extend_from_slice(&self.cost.parallelism.to_le_bytes());
        out.extend_from_slice(&salt);
        out.extend_from_slice(&nonce);
        let sealed = self
            .cipher(&salt, self.cost)?
            .encrypt(
                <&Nonce<_>>::try_from(&nonce[..]).map_err(|_| SyncError::Crypto)?,
                Payload {
                    msg: plain,
                    aad: &out,
                },
            )
            .map_err(|_| SyncError::Crypto)?;
        out.extend_from_slice(&sealed);
        Ok(out)
    }

    /// Decrypts and authenticates a payload.
    ///
    /// # Errors
    /// Fails on a wrong passphrase, tampering or a damaged header.
    pub fn open(&self, sealed: &[u8]) -> Result<Zeroizing<Vec<u8>>, SyncError> {
        let header = sealed
            .get(..HEADER_LEN)
            .ok_or(SyncError::Corrupt("truncated"))?;
        if &header[..MAGIC.len()] != MAGIC || header[MAGIC.len()] != FORMAT {
            return Err(SyncError::Corrupt("not a sync payload"));
        }
        let cost = KdfCost {
            memory_kib: read_u32(header, 9)?,
            iterations: read_u32(header, 13)?,
            parallelism: read_u32(header, 17)?,
        };
        if !cost.is_acceptable() {
            return Err(SyncError::Corrupt("unacceptable key derivation settings"));
        }
        self.cipher(&header[SALT_AT..NONCE_AT], cost)?
            .decrypt(
                <&Nonce<_>>::try_from(&header[NONCE_AT..HEADER_LEN])
                    .map_err(|_| SyncError::Corrupt("bad nonce"))?,
                Payload {
                    msg: &sealed[HEADER_LEN..],
                    aad: header,
                },
            )
            .map(Zeroizing::new)
            .map_err(|_| SyncError::Decrypt)
    }
}
