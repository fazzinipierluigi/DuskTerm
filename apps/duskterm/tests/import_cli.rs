//! The `--import-tabby` command, with generated fixtures and temporary directories only.
#![cfg(feature = "tabby-import")]
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::format_collect)]

use aes::Aes256;
use base64::Engine;
use base64::engine::general_purpose::STANDARD;
use cbc::cipher::block_padding::Pkcs7;
use cbc::cipher::{BlockEncryptMut, KeyIvInit};
use dt_secrets::Vault;
use sha2::Sha512;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

const SOURCE: &str = "profiles:\n  - id: one\n    type: local\n    name: Imported shell\n    options:\n      command: /bin/sh\n  - id: two\n    type: ssh\n    name: Lab\n    options:\n      host: lab.test\n      user: dusk\n      password: never-copy-me\n";

struct Dirs {
    config: PathBuf,
    source: PathBuf,
}

fn dirs() -> Dirs {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let root = std::env::temp_dir().join(format!("dt-import-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    fs::create_dir_all(root.join("config")).unwrap();
    fs::create_dir_all(root.join("tabby")).unwrap();
    let source = root.join("tabby/config.yaml");
    fs::write(&source, SOURCE).unwrap();
    Dirs {
        config: root.join("config"),
        source,
    }
}

/// Gives the run a `DuskTerm` vault, so imported secrets go there. Without one they go to the
/// system keychain, which CI machines do not have; the product still refuses to import then.
fn with_app_vault(dirs: &Dirs) {
    Vault::create(
        &dirs.config.join("vault.bin"),
        VAULT_PHRASE,
        dt_secrets::KdfParams::DEFAULT,
    )
    .unwrap()
    .save()
    .unwrap();
}

const VAULT_PHRASE: &str = "app phrase";
const VAULT_INPUT: &str = "app phrase\n";

fn run(dirs: &Dirs, extra: &[&str], stdin: &str) -> Output {
    let mut child = Command::new(env!("CARGO_BIN_EXE_duskterm"))
        .arg("--import-tabby")
        .arg(&dirs.source)
        .args(extra)
        .env("DUSKTERM_CONFIG_DIR", &dirs.config)
        // Never read the developer's real ~/.ssh/known_hosts.
        .env("DUSKTERM_USER_KNOWN_HOSTS", "")
        .env_remove("TABBY_CONFIG_DIRECTORY")
        // Never reach a real Secret Service: the tests must pass the same with or without one.
        .env("DBUS_SESSION_BUS_ADDRESS", "unix:path=/nonexistent")
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child
        .stdin
        .take()
        .unwrap()
        .write_all(stdin.as_bytes())
        .unwrap();
    child.wait_with_output().unwrap()
}

fn names(dir: &Path) -> Vec<String> {
    let mut names: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .flatten()
        .map(|entry| entry.file_name().to_string_lossy().into_owned())
        .collect();
    names.sort();
    names
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

fn with_vault(passphrase: &str) -> String {
    let (salt, iv) = ([1u8; 8], [2u8; 16]);
    let body = r#"{"secrets":[{"type":"ssh:password","key":{"user":"dusk","host":"lab.test","port":22},"value":"vault-secret"}]}"#;
    let mut key = [0; 32];
    pbkdf2::pbkdf2_hmac::<Sha512>(passphrase.as_bytes(), &salt, 100_000, &mut key);
    let encrypted = cbc::Encryptor::<Aes256>::new(&key.into(), &iv.into())
        .encrypt_padded_vec_mut::<Pkcs7>(body.as_bytes());
    format!(
        "{SOURCE}vault:\n  version: 1\n  contents: {}\n  keySalt: {}\n  iv: {}\n",
        STANDARD.encode(encrypted),
        hex(&salt),
        hex(&iv)
    )
}

#[test]
fn preview_changes_nothing() {
    let dirs = dirs();
    let output = run(&dirs, &[], "");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let text = String::from_utf8_lossy(&output.stdout);
    assert!(
        text.contains("Imported shell") && text.contains("Preview"),
        "{text}"
    );
    assert!(!text.contains("never-copy-me"));
    assert!(!dirs.config.join("config.toml").exists());
}

#[test]
fn apply_writes_a_backup_first() {
    let dirs = dirs();
    // The current schema, so opening the store does not migrate the file before the backup.
    let original = format!(
        "version = {}\n# my comment\n[terminal]\nfont_size = 15.0\n",
        dt_config::CURRENT_VERSION
    );
    let original = original.as_str();
    fs::write(dirs.config.join("config.toml"), original).unwrap();
    with_app_vault(&dirs);
    let output = run(&dirs, &["--apply"], VAULT_INPUT);
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let saved = fs::read_to_string(dirs.config.join("config.toml")).unwrap();
    assert!(
        saved.contains("tabby:one") && saved.contains("# my comment"),
        "{saved}"
    );
    assert!(!saved.contains("never-copy-me"));
    let backup = names(&dirs.config)
        .into_iter()
        .find(|name| name.contains("pre-tabby-import"))
        .unwrap();
    assert_eq!(
        fs::read_to_string(dirs.config.join(backup)).unwrap(),
        original
    );
}

#[test]
fn source_file_is_never_modified() {
    let dirs = dirs();
    let before = fs::metadata(&dirs.source).unwrap().modified().unwrap();
    with_app_vault(&dirs);
    assert!(run(&dirs, &["--apply"], VAULT_INPUT).status.success());
    assert_eq!(fs::read_to_string(&dirs.source).unwrap(), SOURCE);
    assert_eq!(
        fs::metadata(&dirs.source).unwrap().modified().unwrap(),
        before
    );
    assert_eq!(names(dirs.source.parent().unwrap()), ["config.yaml"]);
}

#[test]
fn applying_twice_adds_nothing() {
    let dirs = dirs();
    with_app_vault(&dirs);
    assert!(run(&dirs, &["--apply"], VAULT_INPUT).status.success());
    let first = fs::read_to_string(dirs.config.join("config.toml")).unwrap();
    assert!(run(&dirs, &["--apply"], VAULT_INPUT).status.success());
    assert_eq!(
        fs::read_to_string(dirs.config.join("config.toml")).unwrap(),
        first
    );
}

#[test]
fn invalid_config_is_not_overwritten() {
    let dirs = dirs();
    fs::write(dirs.config.join("config.toml"), "version = 1\n[broken").unwrap();
    let output = run(&dirs, &["--apply"], "");
    assert!(!output.status.success());
    assert_eq!(
        fs::read_to_string(dirs.config.join("config.toml")).unwrap(),
        "version = 1\n[broken"
    );
}

#[test]
fn missing_source_fails() {
    let mut dirs = dirs();
    dirs.source = dirs.source.with_extension("missing");
    assert!(!run(&dirs, &[], "").status.success());
}

#[test]
fn vault_moves_to_an_encrypted_duskterm_vault() {
    let dirs = dirs();
    fs::write(&dirs.source, with_vault("old phrase")).unwrap();
    let output = run(
        &dirs,
        &["--apply", "--vault"],
        "old phrase\nnew phrase\nnew phrase\n",
    );
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    let vault = Vault::open(&dirs.config.join("vault.bin"), "new phrase").unwrap();
    assert_eq!(vault.get("ssh/dusk@lab.test:22"), Some("vault-secret"));
    assert!(
        !fs::read_to_string(dirs.config.join("config.toml"))
            .unwrap()
            .contains("vault-secret")
    );
}

#[test]
fn wrong_vault_passphrase_imports_nothing() {
    let dirs = dirs();
    fs::write(&dirs.source, with_vault("old phrase")).unwrap();
    let output = run(&dirs, &["--apply", "--vault"], "wrong\n");
    assert!(!output.status.success());
    assert!(!dirs.config.join("config.toml").exists());
    assert!(!dirs.config.join("vault.bin").exists());
}

#[test]
fn damaged_vault_with_vault_flag_imports_nothing() {
    let dirs = dirs();
    fs::write(
        &dirs.source,
        format!("{SOURCE}vault: {{ version: 1, contents: abc }}\n"),
    )
    .unwrap();
    let output = run(&dirs, &["--apply", "--vault"], "");
    assert!(!output.status.success());
    assert!(!dirs.config.join("config.toml").exists());
}

#[test]
fn control_characters_in_names_are_not_printed() {
    let dirs = dirs();
    fs::write(&dirs.source, "profiles:\n  - id: x\n    type: local\n    name: \"a\\e[2Jb\"\n    options: { command: /bin/sh }\n").unwrap();
    let output = run(&dirs, &[], "");
    assert!(output.status.success());
    assert!(!output.stdout.contains(&0x1b));
}
