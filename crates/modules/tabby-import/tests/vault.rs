//! Tabby vault reader, tested with fixtures generated in Tabby's documented format.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::format_collect)]

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockEncryptMut, KeyIvInit};
use dt_mod_tabby_import::{ImportError, StoredVault, decrypt_vault, move_secrets};
use dt_secrets::{KdfParams, Vault};
use sha2::Sha512;

const SALT: [u8; 8] = [1, 2, 3, 4, 5, 6, 7, 8];
const IV: [u8; 16] = [9; 16];
const BODY: &str = r#"{"config":{},"secrets":[
  {"type":"ssh:password","key":{"user":"dusk","host":"lab.test","port":22},"value":"fixture-pass"},
  {"type":"ssh:key-passphrase","key":{"hash":"abc"},"value":"fixture-phrase"}
]}"#;

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn fixture(passphrase: &str, body: &str) -> StoredVault {
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(passphrase.as_bytes(), &SALT, 100_000, &mut key);
    let encrypted = cbc::Encryptor::<Aes256>::new(&key.into(), &IV.into())
        .encrypt_padded_vec_mut::<Pkcs7>(body.as_bytes());
    StoredVault {
        version: 1,
        contents: STANDARD.encode(encrypted),
        key_salt: hex(&SALT),
        iv: hex(&IV),
    }
}

#[test]
fn decrypts_generated_fixture() {
    let vault = decrypt_vault(&fixture("phrase", BODY), "phrase").unwrap();
    assert_eq!(vault.len(), 2);
}

#[test]
fn wrong_passphrase_fails() {
    assert!(matches!(
        decrypt_vault(&fixture("phrase", BODY), "wrong"),
        Err(ImportError::VaultDecrypt)
    ));
}

#[test]
fn damaged_vault_fails() {
    let mut stored = fixture("phrase", BODY);
    stored.contents = STANDARD.encode(b"short");
    assert!(decrypt_vault(&stored, "phrase").is_err());
    let mut stored = fixture("phrase", BODY);
    stored.iv = "zz".to_owned();
    assert!(decrypt_vault(&stored, "phrase").is_err());
    let not_json = fixture("phrase", "not json");
    assert!(matches!(
        decrypt_vault(&not_json, "phrase"),
        Err(ImportError::VaultDecrypt)
    ));
}

#[test]
fn unsupported_version_fails() {
    let mut stored = fixture("phrase", BODY);
    stored.version = 2;
    assert!(matches!(
        decrypt_vault(&stored, "phrase"),
        Err(ImportError::VaultVersion(2))
    ));
}

#[test]
fn debug_hides_secrets() {
    let vault = decrypt_vault(&fixture("phrase", BODY), "phrase").unwrap();
    let text = format!("{vault:?}");
    assert!(
        !text.contains("fixture-pass") && !text.contains("fixture-phrase"),
        "{text}"
    );
}

#[test]
fn secrets_move_to_duskterm_vault() {
    let dir = std::env::temp_dir().join(format!("dt-tabby-vault-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cheap = KdfParams {
        memory_kib: 256,
        iterations: 1,
        parallelism: 1,
    };
    let mut target = Vault::create(&dir.join("vault.bin"), "new", cheap).unwrap();
    let source = decrypt_vault(&fixture("phrase", BODY), "phrase").unwrap();
    assert_eq!(move_secrets(&source, &mut target).moved, 2);
    assert_eq!(target.get("ssh/dusk@lab.test:22"), Some("fixture-pass"));
    let again = move_secrets(&source, &mut target);
    assert_eq!(
        (again.moved, again.kept),
        (0, 2),
        "moving again must not add entries"
    );

    assert_eq!(target.keys().len(), 2);
}

#[test]
fn existing_duskterm_secrets_are_kept() {
    let dir = std::env::temp_dir().join(format!("dt-tabby-keep-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let cheap = KdfParams {
        memory_kib: 256,
        iterations: 1,
        parallelism: 1,
    };
    let mut target = Vault::create(&dir.join("vault.bin"), "new", cheap).unwrap();
    target.set("ssh/dusk@lab.test:22", "already-here");
    let source = decrypt_vault(&fixture("phrase", BODY), "phrase").unwrap();
    let moved = move_secrets(&source, &mut target);
    assert_eq!((moved.moved, moved.kept), (1, 1));
    assert_eq!(target.get("ssh/dusk@lab.test:22"), Some("already-here"));
}
