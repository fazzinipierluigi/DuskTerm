//! Updater signing keys and manifest signatures (`updater-keygen`, `updater-sign`).
//!
//! A private key file holds the raw 32-byte ed25519 seed, mode 0600, under the git-ignored
//! `.private/` directory. Its bytes are never printed: only the public key is.

use dt_mod_updater::{DEV_PUBLIC_KEY, RELEASE_PUBLIC_KEY, Version, verify_manifest};
use ed25519_dalek::{Signer, SigningKey};
use std::fs::{self, OpenOptions};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use thiserror::Error;
use zeroize::Zeroizing;

/// The two key names: `dev` signs test feeds, `release` signs published releases.
pub const KEY_NAMES: [&str; 2] = ["dev", "release"];

/// Why a key or signature command failed. Never carries key bytes.
#[derive(Debug, Error)]
pub enum KeyError {
    #[error("unknown key name {0:?}: use dev or release")]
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
/// [`KeyError::UnknownName`] when `name` is neither `dev` nor `release`.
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
