//! Encrypted vault and OS keychain access.

mod vault;

pub use vault::{KdfParams, Vault, VaultError};
