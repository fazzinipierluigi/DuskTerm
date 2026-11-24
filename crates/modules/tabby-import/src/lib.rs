//! `DuskTerm` tabby-import module. Tabby files are only ever read.

mod vault;

pub use vault::{ImportError, StoredVault, TabbyVault, decrypt_vault, move_secrets};
