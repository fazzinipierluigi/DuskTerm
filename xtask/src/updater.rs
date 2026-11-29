//! Updater signing keys, the release's update manifest and its signature (`updater-keygen`,
//! `updater-manifest`, `updater-sign`).
//!
//! A private key file holds the raw 32-byte ed25519 seed, mode 0600, under the git-ignored
//! `.private/` directory. Its bytes are never printed: only the public key is.

use dt_mod_updater::{
    CI_PUBLIC_KEY, DEV_PUBLIC_KEY, EXTRA_FILES, RELEASE_PUBLIC_KEY, UpdateManifest, Version,
    verify_manifest,
};
use ed25519_dalek::{Signer, SigningKey};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;
use zeroize::Zeroizing;

/// The key names: `dev` signs test feeds, `ci` is the release workflow's key (its private half
/// is the GitHub secret `UPDATER_SIGNING_KEY`), `release` is the offline recovery key.
pub const KEY_NAMES: [&str; 3] = ["dev", "release", "ci"];

/// Why a key or signature command failed. Never carries key bytes.
#[derive(Debug, Error)]
pub enum KeyError {
    #[error("unknown key name {0:?}: use dev, release or ci")]
    UnknownName(String),
    #[error("{0} already exists: refusing to overwrite a key")]
    Exists(PathBuf),
    #[error("{0} is not a 32-byte key file")]
    BadKeyFile(PathBuf),
    #[error("{0} is readable by other users: chmod 600 it first")]
    Permissions(PathBuf),
    #[error("{0} does not match the embedded public key for this name")]
    WrongKey(PathBuf),
    #[error("no system randomness: {0}")]
    Random(String),
    #[error("{0}")]
    Manifest(String),
    #[error("{path}: {source}")]
    Io { path: PathBuf, source: io::Error },
}

fn io_error(path: &Path) -> impl FnOnce(io::Error) -> KeyError + '_ {
    move |source| KeyError::Io {
        path: path.to_owned(),
        source,
    }
}

/// `<dir>/updater-<name>.key` for a known key name.
///
/// # Errors
/// [`KeyError::UnknownName`] when `name` is not one of [`KEY_NAMES`].
pub fn key_path(dir: &Path, name: &str) -> Result<PathBuf, KeyError> {
    if KEY_NAMES.contains(&name) {
        Ok(dir.join(format!("updater-{name}.key")))
    } else {
        Err(KeyError::UnknownName(name.to_owned()))
    }
}

/// The public key embedded in the updater for a key name.
///
/// # Errors
/// [`KeyError::UnknownName`] when `name` is neither `dev` nor `release`.
pub fn embedded_public_key(name: &str) -> Result<[u8; 32], KeyError> {
    match name {
        "dev" => Ok(DEV_PUBLIC_KEY),
        "release" => Ok(RELEASE_PUBLIC_KEY),
        "ci" => Ok(CI_PUBLIC_KEY),
        other => Err(KeyError::UnknownName(other.to_owned())),
    }
}

/// Creates a new key pair in `dir` and returns only its public key.
///
/// The file is created with `create_new` and mode 0600, so an existing key is never replaced.
///
/// # Errors
/// [`KeyError::Exists`] when the key file already exists, or an I/O or randomness error.
pub fn keygen(dir: &Path, name: &str) -> Result<[u8; 32], KeyError> {
    let path = key_path(dir, name)?;
    if !dir.exists() {
        fs::create_dir_all(dir).map_err(io_error(dir))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(dir, fs::Permissions::from_mode(0o700)).map_err(io_error(dir))?;
        }
    }
    let mut options = OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&path).map_err(|source| {
        if source.kind() == io::ErrorKind::AlreadyExists {
            KeyError::Exists(path.clone())
        } else {
            io_error(&path)(source)
        }
    })?;
    let mut seed = Zeroizing::new([0_u8; 32]);
    if let Err(error) = getrandom::fill(seed.as_mut_slice()) {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(KeyError::Random(error.to_string()));
    }
    let public = SigningKey::from_bytes(&seed).verifying_key().to_bytes();
    let written = file
        .write_all(seed.as_slice())
        .and_then(|()| file.sync_all());
    if let Err(source) = written {
        drop(file);
        let _ = fs::remove_file(&path);
        return Err(io_error(&path)(source));
    }
    Ok(public)
}

fn load_key(path: &Path) -> Result<SigningKey, KeyError> {
    let mut file = fs::File::open(path).map_err(io_error(path))?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = file
            .metadata()
            .map_err(io_error(path))?
            .permissions()
            .mode();
        if mode & 0o077 != 0 {
            return Err(KeyError::Permissions(path.to_owned()));
        }
    }
    let mut bytes = Zeroizing::new(Vec::with_capacity(33));
    Read::take(&mut file, 33)
        .read_to_end(&mut bytes)
        .map_err(io_error(path))?;
    let seed: Zeroizing<[u8; 32]> = Zeroizing::new(
        bytes
            .as_slice()
            .try_into()
            .map_err(|_| KeyError::BadKeyFile(path.to_owned()))?,
    );
    Ok(SigningKey::from_bytes(&seed))
}

/// Signs `manifest` with the key in `key_file` and writes `<manifest>.sig` (64 raw bytes).
///
/// The key must match `expected_public`, and the signed manifest must pass
/// [`verify_manifest`] before the signature file is written.
///
/// # Errors
/// [`KeyError::WrongKey`], [`KeyError::Manifest`], or a key-file or I/O error.
pub fn sign_manifest(
    key_file: &Path,
    manifest: &Path,
    expected_public: &[u8; 32],
) -> Result<(PathBuf, Version), KeyError> {
    let key = load_key(key_file)?;
    let public = key.verifying_key();
    if public.to_bytes() != *expected_public {
        return Err(KeyError::WrongKey(key_file.to_owned()));
    }
    let bytes = fs::read(manifest).map_err(io_error(manifest))?;
    let signature = key.sign(&bytes).to_bytes();
    let parsed = verify_manifest(&bytes, &signature, &public)
        .map_err(|error| KeyError::Manifest(format!("{}: {error}", manifest.display())))?;
    let mut name = manifest.as_os_str().to_owned();
    name.push(".sig");
    let out = PathBuf::from(name);
    fs::write(&out, signature).map_err(io_error(&out))?;
    Ok((out, parsed.version))
}

/// A public key as a Rust array literal, ready to paste into `manifest.rs`.
#[must_use]
pub fn rust_array(key: &[u8; 32]) -> String {
    let bytes: Vec<String> = key.iter().map(|byte| format!("0x{byte:02x}")).collect();
    format!("[{}]", bytes.join(", "))
}

/// Prefix of the release assets the updater downloads, one raw file each:
/// `duskterm-update-<asset>-<file>`. They never start with `duskterm-<version>-`, so the
/// release's `latest.json` of archives does not list them.
pub const UPDATE_PREFIX: &str = "duskterm-update-";

/// Each release asset the updater serves: its matrix name, its manifest target, its binary,
/// and whether the `ConPTY` bundle ([`EXTRA_FILES`]) is installed beside it.
pub const UPDATE_ASSETS: [(&str, &str, &str, bool); 3] = [
    (
        "linux-x86_64",
        "x86_64-unknown-linux-gnu",
        "duskterm",
        false,
    ),
    (
        "windows-x86_64",
        "x86_64-pc-windows-msvc",
        "duskterm.exe",
        true,
    ),
    (
        "windows-arm64",
        "aarch64-pc-windows-msvc",
        "duskterm.exe",
        true,
    ),
];

fn hex_sha256(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    use std::fmt::Write as _;
    Sha256::digest(bytes)
        .iter()
        .fold(String::with_capacity(64), |mut out, byte| {
            let _ = write!(out, "{byte:02x}");
            out
        })
}

/// `url`, `sha256` and `size` of `<dir>/duskterm-update-<asset>-<file>`, published at
/// `<base_url>/<that name>`.
fn entry(
    dir: &Path,
    base_url: &str,
    asset: &str,
    file: &str,
) -> Result<serde_json::Map<String, serde_json::Value>, KeyError> {
    let name = format!("{UPDATE_PREFIX}{asset}-{file}");
    let path = dir.join(&name);
    let bytes = fs::read(&path).map_err(io_error(&path))?;
    let mut entry = serde_json::Map::new();
    entry.insert(
        "url".into(),
        format!("{}/{name}", base_url.trim_end_matches('/')).into(),
    );
    entry.insert("sha256".into(), hex_sha256(&bytes).into());
    entry.insert("size".into(), (bytes.len() as u64).into());
    Ok(entry)
}

/// The update manifest of a release (`docs/updater-manifest.md`), from the update assets in
/// `dir`: every target in [`UPDATE_ASSETS`], each Windows one with the three `ConPTY` files.
/// Every asset is required, so a release never publishes a manifest with a target or a bundle
/// file missing.
///
/// The result is checked with [`verify_manifest`] (signed with a throwaway key) before it is
/// returned. It is not signed: the release key stays offline, and `updater-sign` signs the
/// exact bytes written.
///
/// # Errors
/// [`KeyError::Io`] for a missing asset, [`KeyError::Manifest`] for a manifest the updater
/// would refuse.
pub fn release_manifest(
    version: &str,
    base_url: &str,
    dir: &Path,
) -> Result<(Vec<u8>, UpdateManifest), KeyError> {
    let mut targets = serde_json::Map::new();
    for (asset, target, binary, bundle) in UPDATE_ASSETS {
        let mut artifact = entry(dir, base_url, asset, binary)?;
        if bundle {
            let files = EXTRA_FILES
                .iter()
                .map(|file| {
                    let mut item = serde_json::Map::new();
                    item.insert("name".into(), (*file).into());
                    item.extend(entry(dir, base_url, asset, file)?);
                    Ok(serde_json::Value::Object(item))
                })
                .collect::<Result<Vec<_>, KeyError>>()?;
            artifact.insert("files".into(), files.into());
        }
        targets.insert(target.into(), artifact.into());
    }
    let mut manifest = serde_json::Map::new();
    manifest.insert("version".into(), version.into());
    manifest.insert("targets".into(), targets.into());
    let mut bytes = serde_json::to_vec_pretty(&manifest)
        .map_err(|error| KeyError::Manifest(error.to_string()))?;
    bytes.push(b'\n');
    let check = SigningKey::from_bytes(&[7; 32]);
    let parsed = verify_manifest(
        &bytes,
        &check.sign(&bytes).to_bytes(),
        &check.verifying_key(),
    )
    .map_err(|error| KeyError::Manifest(error.to_string()))?;
    Ok((bytes, parsed))
}
