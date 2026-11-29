//! The signed update manifest: format, signature check, versions and the artifact choice.
//!
//! The format is documented key by key in `docs/updater-manifest.md`.

use ed25519_dalek::{Signature, VerifyingKey};
use serde::Deserialize;
use std::collections::BTreeMap;
use std::fmt;
use std::io;
use std::str::FromStr;
use thiserror::Error;

/// Development public key, embedded in every build until the first release.
pub const DEV_PUBLIC_KEY: [u8; 32] = [
    0x65, 0xf8, 0xbc, 0x81, 0x05, 0x5b, 0x00, 0xa7, 0xdc, 0xf3, 0x76, 0x43, 0xf2, 0xb6, 0x92, 0xee,
    0xf6, 0xdf, 0xc4, 0x85, 0xab, 0x39, 0xb7, 0x9c, 0x74, 0x21, 0xbd, 0x31, 0x13, 0x71, 0xaa, 0x5a,
];

/// Recovery public key. Its private half is kept offline by the owner; it signs a manifest only
/// when the CI key is lost or must be replaced.
pub const RELEASE_PUBLIC_KEY: [u8; 32] = [
    0xbc, 0x9e, 0xea, 0xeb, 0xe8, 0x0f, 0xc0, 0xde, 0xdb, 0xbf, 0x2a, 0x91, 0x0f, 0x75, 0xb8, 0xec,
    0xaa, 0x8b, 0xc9, 0xeb, 0x7c, 0x10, 0x95, 0x10, 0xac, 0xb7, 0x44, 0x4d, 0x56, 0xdd, 0x78, 0xc4,
];

/// CI public key. The release workflow signs every feed with its private half, the GitHub
/// secret `UPDATER_SIGNING_KEY`.
pub const CI_PUBLIC_KEY: [u8; 32] = [
    0xca, 0xfd, 0xa0, 0x7e, 0xfb, 0x0e, 0x7f, 0x5b, 0x49, 0x66, 0x29, 0x77, 0xcd, 0x4c, 0x61, 0x75,
    0xe0, 0xaf, 0x5d, 0x7f, 0x69, 0x7f, 0x7f, 0xbc, 0x1a, 0x7f, 0xa2, 0xfb, 0x4b, 0xb3, 0x16, 0xf8,
];

/// The keys this build trusts: a manifest signed by either one is accepted, so losing one key
/// does not stop updates. A build signed by a still-trusted key can carry a new set.
/// `cargo xtask release-check` refuses a release that trusts the development key.
pub const TRUSTED_KEYS: [[u8; 32]; 2] = [CI_PUBLIC_KEY, RELEASE_PUBLIC_KEY];

/// The manifest target this build updates from.
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"))]
pub const TARGET: &str = "x86_64-pc-windows-msvc";
/// The manifest target this build updates from.
#[cfg(all(target_os = "windows", target_arch = "x86_64", target_env = "gnu"))]
pub const TARGET: &str = "x86_64-pc-windows-gnu";
/// The manifest target this build updates from.
#[cfg(all(target_os = "windows", target_arch = "aarch64", target_env = "msvc"))]
pub const TARGET: &str = "aarch64-pc-windows-msvc";
/// The manifest target this build updates from.
#[cfg(all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"))]
pub const TARGET: &str = "x86_64-unknown-linux-gnu";
/// The [`TARGET`] of a build with no published target: [`pick`] never matches it.
const UNSUPPORTED_TARGET: &str = "unsupported";

/// No published target: no manifest entry ever matches.
#[cfg(not(any(
    all(target_os = "windows", target_arch = "x86_64", target_env = "msvc"),
    all(target_os = "windows", target_arch = "x86_64", target_env = "gnu"),
    all(target_os = "windows", target_arch = "aarch64", target_env = "msvc"),
    all(target_os = "linux", target_arch = "x86_64", target_env = "gnu"),
)))]
pub const TARGET: &str = UNSUPPORTED_TARGET;

/// The only names an extra file is installed under: Microsoft's `ConPTY` bundle beside the
/// binary. Another plain name is skipped with a warning (a file of a later format); a path,
/// a drive or a device name makes the whole manifest invalid before anything is downloaded.
pub const EXTRA_FILES: [&str; 3] = ["conpty.dll", "OpenConsole.exe", "LICENSE-ConPTY.txt"];

/// Why an update check or install failed.
#[derive(Debug, Error)]
pub enum UpdateError {
    #[error("the manifest signature is not valid")]
    Signature,
    #[error("invalid update manifest: {0}")]
    Manifest(String),
    #[error("update download failed: {0}")]
    Http(String),
    #[error("the download size does not match the manifest")]
    Size,
    #[error("the download checksum does not match the manifest")]
    Checksum,
    #[error(transparent)]
    Io(#[from] io::Error),
    #[error("the installed binary is not writable")]
    NotWritable,
    #[error("the installed binary is managed by a package manager")]
    PackageManaged,
    #[error("the update was cancelled")]
    Cancelled,
    /// Another `DuskTerm` holds the update lock of this install.
    #[error("another DuskTerm is installing an update")]
    Busy,
    /// An earlier update was cut short and could not be undone yet.
    #[error(
        "an earlier update was interrupted and could not be undone yet; restart DuskTerm and try again"
    )]
    Interrupted,
    /// The binary could not be replaced nor renamed back: it is at this path.
    #[error("the update failed and the binary was left at {}; rename it back to start DuskTerm", .0.display())]
    LeftAside(std::path::PathBuf),
}

/// A release version like the release tags (no `v`): `X.Y.Z`, or a pre-release `X.Y.Z-aN`
/// (alpha), `X.Y.Z-bN` (beta) or `X.Y.Z-rcN` (release candidate). Every number is ASCII digits
/// without leading zeros, `N` is at least 1. Pre-releases come before their final version:
/// `-aN` < `-bN` < `-rcN` < `X.Y.Z`, and the same kind orders by `N`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Version {
    pub major: u32,
    pub minor: u32,
    pub patch: u32,
    pub pre: Option<Pre>,
}

/// The pre-release part of a [`Version`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pre {
    pub kind: PreKind,
    pub n: u32,
}

/// Pre-release kinds, in release order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum PreKind {
    Alpha,
    Beta,
    Rc,
}

impl PreKind {
    fn suffix(self) -> &'static str {
        match self {
            Self::Alpha => "a",
            Self::Beta => "b",
            Self::Rc => "rc",
        }
    }
}

impl Version {
    /// A final version `major.minor.patch`.
    #[must_use]
    pub const fn new(major: u32, minor: u32, patch: u32) -> Self {
        Self {
            major,
            minor,
            patch,
            pre: None,
        }
    }

    /// Whether this is an alpha, beta or release candidate.
    #[must_use]
    pub const fn is_prerelease(&self) -> bool {
        self.pre.is_some()
    }
}

impl Ord for Version {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        (self.major, self.minor, self.patch)
            .cmp(&(other.major, other.minor, other.patch))
            .then_with(|| match (self.pre, other.pre) {
                (None, None) => std::cmp::Ordering::Equal,
                // A final version comes after its pre-releases.
                (None, Some(_)) => std::cmp::Ordering::Greater,
                (Some(_), None) => std::cmp::Ordering::Less,
                (Some(left), Some(right)) => left.cmp(&right),
            })
    }
}

impl PartialOrd for Version {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

/// A number without leading zeros, as in semver: `0` and `10` are fine, `01` is refused.
fn number(text: &str) -> Option<u32> {
    let digits = !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_digit());
    (digits && (text.len() == 1 || !text.starts_with('0')))
        .then(|| text.parse().ok())
        .flatten()
}

impl FromStr for Version {
    type Err = UpdateError;

    fn from_str(text: &str) -> Result<Self, Self::Err> {
        let invalid = || {
            UpdateError::Manifest(format!(
                "version {text:?} is not X.Y.Z, X.Y.Z-aN, X.Y.Z-bN or X.Y.Z-rcN"
            ))
        };
        let (release, pre) = match text.split_once('-') {
            Some((release, pre)) => (release, Some(pre)),
            None => (text, None),
        };
        let pre = pre
            .map(|pre| {
                [PreKind::Rc, PreKind::Alpha, PreKind::Beta]
                    .into_iter()
                    .find_map(|kind| {
                        let n = number(pre.strip_prefix(kind.suffix())?)?;
                        (n >= 1).then_some(Pre { kind, n })
                    })
                    .ok_or_else(invalid)
            })
            .transpose()?;
        let mut parts = release.split('.').map(number);
        let (Some(Some(major)), Some(Some(minor)), Some(Some(patch)), None) =
            (parts.next(), parts.next(), parts.next(), parts.next())
        else {
            return Err(invalid());
        };
        Ok(Self {
            major,
            minor,
            patch,
            pre,
        })
    }
}

impl fmt::Display for Version {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(formatter, "{}.{}.{}", self.major, self.minor, self.patch)?;
        if let Some(pre) = self.pre {
            write!(formatter, "-{}{}", pre.kind.suffix(), pre.n)?;
        }
        Ok(())
    }
}

/// One downloadable binary for one target.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Artifact {
    pub url: String,
    /// Lowercase hex SHA-256 of the file, 64 characters.
    pub sha256: String,
    /// Exact file size in bytes.
    pub size: u64,
    /// Files installed beside the binary with it, in manifest order; empty for most targets.
    pub files: Vec<ExtraFile>,
}

/// A file installed beside the binary, such as `conpty.dll` on Windows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ExtraFile {
    /// A plain name from [`EXTRA_FILES`], never a path.
    pub name: String,
    pub url: String,
    /// Lowercase hex SHA-256 of the file, 64 characters.
    pub sha256: String,
    /// Exact file size in bytes.
    pub size: u64,
}

/// A verified update manifest.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct UpdateManifest {
    pub version: Version,
    /// Keyed by Rust target triple, for example `x86_64-unknown-linux-gnu`.
    pub targets: BTreeMap<String, Artifact>,
}

/// Unknown keys are ignored at every level, so a later format can add optional keys
/// without stopping older builds from updating.
#[derive(Deserialize)]
struct RawManifest {
    version: String,
    targets: BTreeMap<String, RawArtifact>,
}

#[derive(Deserialize)]
struct RawArtifact {
    url: String,
    sha256: String,
    size: u64,
    /// Absent in manifests from before 2026-11-28: no extra files.
    #[serde(default)]
    files: Vec<RawFile>,
}

#[derive(Deserialize)]
struct RawFile {
    name: String,
    url: String,
    sha256: String,
    size: u64,
}

/// The rules every downloaded file meets: https URL, lowercase hex SHA-256, non-zero size.
fn check_download(
    url: &str,
    sha256: &str,
    size: u64,
    bad: impl Fn(&str) -> UpdateError,
) -> Result<(), UpdateError> {
    if !(url.starts_with("https://") || dt_http::loopback_http(url))
        || url.len() <= "https://".len()
    {
        return Err(bad(
            "url must be https:// (http:// only on a loopback host)",
        ));
    }
    if sha256.len() != 64
        || !sha256
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
    {
        return Err(bad("sha256 must be 64 lowercase hex characters"));
    }
    if size == 0 {
        return Err(bad("size must be greater than zero"));
    }
    Ok(())
}

/// A plain file name from [`EXTRA_FILES`]: no separator, drive, `.` or `..`, exact case.
fn plain_name(name: &str) -> bool {
    const DEVICES: [&str; 4] = ["con", "prn", "aux", "nul"];
    let stem = name
        .split('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    let numbered = |prefix: &str| {
        stem.strip_prefix(prefix)
            .is_some_and(|rest| rest.len() == 1 && rest.bytes().all(|byte| byte.is_ascii_digit()))
    };
    let device = DEVICES.contains(&stem.as_str()) || numbered("com") || numbered("lpt");
    !name.is_empty()
        && name != "."
        && name != ".."
        && !device
        && !name.ends_with(['.', ' '])
        && !name.contains(['/', '\\', ':', '<', '>', '"', '|', '?', '*'])
        && !name.chars().any(char::is_control)
}

/// Whether a target key is a Windows triple, the only kind whose binary gets extra files.
fn windows_target(target: &str) -> bool {
    target.contains("-windows-")
}

fn artifact(target: &str, raw: RawArtifact) -> Result<Artifact, UpdateError> {
    let bad = |what: &str| UpdateError::Manifest(format!("target {target:?}: {what}"));
    if target.is_empty() {
        return Err(bad("empty target name"));
    }
    check_download(&raw.url, &raw.sha256, raw.size, bad)?;
    if !raw.files.is_empty() && !windows_target(target) {
        return Err(bad("files is only allowed for a Windows target"));
    }
    let mut files: Vec<ExtraFile> = Vec::with_capacity(raw.files.len());
    let mut seen: Vec<&str> = Vec::with_capacity(raw.files.len());
    for file in &raw.files {
        let name = file.name.as_str();
        let bad_file = |what: &str| bad(&format!("file {name:?}: {what}"));
        if !plain_name(name) {
            return Err(bad_file(
                "must be a plain file name, not a path or a device",
            ));
        }
        if seen.contains(&name) {
            return Err(bad_file("listed twice"));
        }
        seen.push(name);
        check_download(&file.url, &file.sha256, file.size, bad_file)?;
        if !EXTRA_FILES.contains(&name) {
            // A file of a later format: never written, and this build still updates.
            tracing::warn!(
                target,
                file = name,
                "skipped an update file this build does not know"
            );
            continue;
        }
        files.push(ExtraFile {
            name: name.to_owned(),
            url: file.url.clone(),
            sha256: file.sha256.clone(),
            size: file.size,
        });
    }
    Ok(Artifact {
        url: raw.url,
        sha256: raw.sha256,
        size: raw.size,
        files,
    })
}

/// Checks the detached signature over the exact manifest bytes, then parses them.
///
/// Nothing in `bytes` is parsed before the signature passes.
///
/// # Errors
/// [`UpdateError::Signature`] when the signature does not verify with `key`;
/// [`UpdateError::Manifest`] when signed bytes are not a valid manifest.
pub fn verify_manifest(
    bytes: &[u8],
    signature: &[u8; 64],
    key: &VerifyingKey,
) -> Result<UpdateManifest, UpdateError> {
    key.verify_strict(bytes, &Signature::from_bytes(signature))
        .map_err(|_| UpdateError::Signature)?;
    let raw: RawManifest =
        serde_json::from_slice(bytes).map_err(|error| UpdateError::Manifest(error.to_string()))?;
    let version = raw.version.parse()?;
    if raw.targets.is_empty() {
        return Err(UpdateError::Manifest("targets is empty".to_owned()));
    }
    let targets = raw
        .targets
        .into_iter()
        .map(|(target, entry)| Ok((target.clone(), artifact(&target, entry)?)))
        .collect::<Result<_, UpdateError>>()?;
    Ok(UpdateManifest { version, targets })
}

/// [`verify_manifest`] with the first of `keys` the signature verifies with.
///
/// # Errors
/// [`UpdateError::Signature`] when no key verifies it (or `keys` is empty);
/// [`UpdateError::Manifest`] when signed bytes are not a valid manifest.
pub fn verify_with_any(
    bytes: &[u8],
    signature: &[u8; 64],
    keys: &[VerifyingKey],
) -> Result<UpdateManifest, UpdateError> {
    let key = keys
        .iter()
        .find(|key| {
            key.verify_strict(bytes, &Signature::from_bytes(signature))
                .is_ok()
        })
        .ok_or(UpdateError::Signature)?;
    verify_manifest(bytes, signature, key)
}

/// The artifact for `target` when the manifest is strictly newer than `current`.
///
/// The `"unsupported"` placeholder [`TARGET`] of a build with no in-app updates (macOS, other
/// architectures) never matches, even if a feed carries an entry under that name.
#[must_use]
pub fn pick<'a>(
    manifest: &'a UpdateManifest,
    target: &str,
    current: Version,
) -> Option<&'a Artifact> {
    (manifest.version > current && target != UNSUPPORTED_TARGET)
        .then(|| manifest.targets.get(target))
        .flatten()
}

/// The embedded trusted keys ([`TRUSTED_KEYS`]) as verifying keys.
///
/// # Errors
/// [`UpdateError::Signature`] if embedded bytes are not a valid ed25519 point.
pub fn trusted_keys() -> Result<Vec<VerifyingKey>, UpdateError> {
    TRUSTED_KEYS
        .iter()
        .map(|key| VerifyingKey::from_bytes(key).map_err(|_| UpdateError::Signature))
        .collect()
}
