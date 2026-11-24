//! Encrypted vault behavior.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_secrets::{KdfParams, Vault, VaultError};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const FAST: KdfParams = KdfParams {
    memory_kib: 256,
    iterations: 1,
    parallelism: 1,
};

fn file() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dt-vault-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("vault.bin")
}

fn saved(path: &Path) -> Vault {
    let mut vault = Vault::create(path, "correct horse", FAST).unwrap();
    vault.set("ssh/prod", "s3cret-value");
    vault.save().unwrap();
    vault
}

#[test]
fn round_trip() {
    let path = file();
    saved(&path);
    let mut vault = Vault::open(&path, "correct horse").unwrap();
    assert_eq!(vault.get("ssh/prod"), Some("s3cret-value"));
    assert_eq!(vault.keys(), ["ssh/prod"]);
    assert!(vault.remove("ssh/prod"));
    vault.save().unwrap();
    assert_eq!(
        Vault::open(&path, "correct horse").unwrap().get("ssh/prod"),
        None
    );
}

#[test]
fn wrong_passphrase_fails() {
    let path = file();
    saved(&path);
    assert!(matches!(
        Vault::open(&path, "wrong"),
        Err(VaultError::Decrypt)
    ));
}

#[test]
fn tampering_is_detected() {
    let path = file();
    saved(&path);
    let original = fs::read(&path).unwrap();
    for index in [9, 14, 30, original.len() / 2 + 20, original.len() - 1] {
        let mut bytes = original.clone();
        bytes[index] ^= 1;
        fs::write(&path, &bytes).unwrap();
        assert!(Vault::open(&path, "correct horse").is_err(), "byte {index}");
    }
    fs::write(&path, &original[..original.len() / 2]).unwrap();
    assert!(Vault::open(&path, "correct horse").is_err());
}

#[test]
fn newer_version_is_not_overwritten() {
    let path = file();
    saved(&path);
    let mut bytes = fs::read(&path).unwrap();
    bytes[8] = 2;
    fs::write(&path, &bytes).unwrap();
    assert!(matches!(
        Vault::open(&path, "correct horse"),
        Err(VaultError::NewerVersion(2))
    ));
    assert!(matches!(
        Vault::create(&path, "other", FAST),
        Err(VaultError::AlreadyExists)
    ));
    assert_eq!(fs::read(&path).unwrap(), bytes);
}

#[test]
fn hostile_kdf_is_rejected() {
    let path = file();
    saved(&path);
    let mut bytes = fs::read(&path).unwrap();
    bytes[9..13].copy_from_slice(&u32::MAX.to_le_bytes());
    fs::write(&path, &bytes).unwrap();
    assert!(matches!(
        Vault::open(&path, "correct horse"),
        Err(VaultError::Corrupt(_))
    ));
}

#[test]
fn change_passphrase() {
    let path = file();
    let mut vault = saved(&path);
    vault.change_passphrase("new phrase").unwrap();
    vault.save().unwrap();
    assert!(Vault::open(&path, "correct horse").is_err());
    assert_eq!(
        Vault::open(&path, "new phrase").unwrap().get("ssh/prod"),
        Some("s3cret-value")
    );
}

#[test]
fn file_is_private_and_opaque() {
    let path = file();
    saved(&path);
    let bytes = fs::read(&path).unwrap();
    assert!(!bytes.windows(6).any(|window| window == b"s3cret"));
    assert!(!bytes.windows(4).any(|window| window == b"prod"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    let names: Vec<_> = fs::read_dir(path.parent().unwrap())
        .unwrap()
        .flatten()
        .map(|e| e.file_name())
        .collect();
    assert_eq!(names.len(), 1, "temporary files left: {names:?}");
}

#[test]
fn debug_hides_secrets() {
    let path = file();
    let vault = saved(&path);
    let text = format!("{vault:?}");
    assert!(
        !text.contains("s3cret") && !text.contains("correct horse"),
        "{text}"
    );
}

/// The approved v1 format: a vault written by the first release's crates must still open.
#[test]
fn opens_the_v1_fixture() {
    let fixture = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v1.vault");
    let copy = file();
    fs::copy(&fixture, &copy).unwrap();
    let vault = Vault::open(&copy, "fixture passphrase").unwrap();
    assert_eq!(vault.get("ssh/dusk@example.org:22"), Some("pässwörd"));
    assert_eq!(vault.get("env/p/TOKEN"), Some("t0ken"));
    assert!(Vault::open(&copy, "wrong").is_err());
}
