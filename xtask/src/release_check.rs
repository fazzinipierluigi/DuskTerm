//! Validates that a tag may be released from a given commit.

use serde::{Deserialize, Deserializer};
use std::path::Path;
use std::process::Command;
use thiserror::Error;

/// CI jobs that must succeed on the tagged commit.
pub const REQUIRED_CHECKS: [&str; 5] = [
    "ci-check (ubuntu-24.04)",
    "ci-check (macos-15)",
    "ci-check (windows-2025)",
    "ci-deny",
    "ci-budgets",
];

/// One GitHub check run.
#[derive(Clone, Debug, Deserialize)]
pub struct CheckRun {
    pub name: String,
    pub status: String,
    pub conclusion: Option<String>,
    #[serde(default, deserialize_with = "null_as_empty")]
    pub started_at: String,
}

fn null_as_empty<'de, D: Deserializer<'de>>(deserializer: D) -> Result<String, D::Error> {
    Ok(Option::<String>::deserialize(deserializer)?.unwrap_or_default())
}

/// Why a release must not proceed.
#[derive(Debug, Error)]
pub enum ReleaseError {
    #[error("tag {0:?} does not match ^[0-9]+\\.[0-9]+\\.[0-9]+$")]
    InvalidTag(String),
    #[error("commit {sha} is not an ancestor of {main_ref}")]
    NotOnMain { sha: String, main_ref: String },
    #[error("Cargo.toml version {version} does not match tag {tag}")]
    VersionMismatch { version: String, tag: String },
    #[error("required CI is not green: {0}")]
    CiNotGreen(String),
    #[error("git failed: {0}")]
    Git(String),
    #[error("invalid Cargo.toml at the tagged commit: {0}")]
    Manifest(String),
    #[error(
        "development key trusted: remove DEV_PUBLIC_KEY from TRUSTED_KEYS in crates/modules/updater/src/manifest.rs"
    )]
    DevKeyEmbedded,
}

/// Returns whether `tag` is exactly three dot-separated ASCII number groups without leading zeros.
#[must_use]
pub fn valid_tag(tag: &str) -> bool {
    let parts: Vec<&str> = tag.split('.').collect();
    parts.len() == 3
        && parts.iter().all(|part| {
            // No leading zeros, as in semver and the updater's `Version`.
            !part.is_empty()
                && part.bytes().all(|byte| byte.is_ascii_digit())
                && (part.len() == 1 || !part.starts_with('0'))
        })
}

/// Requires the latest attempt of every required job to have succeeded.
///
/// # Errors
/// Returns [`ReleaseError::CiNotGreen`] naming the first missing or unsuccessful job.
pub fn ci_green(runs: &[CheckRun]) -> Result<(), ReleaseError> {
    for required in REQUIRED_CHECKS {
        let latest = runs
            .iter()
            .filter(|run| run.name == required)
            .max_by(|left, right| left.started_at.cmp(&right.started_at))
            .ok_or_else(|| ReleaseError::CiNotGreen(format!("{required} is missing")))?;
        if latest.status != "completed" || latest.conclusion.as_deref() != Some("success") {
            return Err(ReleaseError::CiNotGreen(format!(
                "{required} is {} ({})",
                latest.status,
                latest.conclusion.as_deref().unwrap_or("no conclusion")
            )));
        }
    }
    Ok(())
}

/// Refuses a trusted key set that contains the development key.
///
/// # Errors
/// [`ReleaseError::DevKeyEmbedded`] when `trusted` contains `dev`.
pub fn release_key_check(trusted: &[[u8; 32]], dev: &[u8; 32]) -> Result<(), ReleaseError> {
    if trusted.contains(dev) {
        Err(ReleaseError::DevKeyEmbedded)
    } else {
        Ok(())
    }
}

/// Requires the updater compiled into this build to trust only release keys.
///
/// # Errors
/// Returns [`ReleaseError::DevKeyEmbedded`] while `TRUSTED_KEYS` contains `DEV_PUBLIC_KEY`.
pub fn release_key_is_embedded() -> Result<(), ReleaseError> {
    release_key_check(
        &dt_mod_updater::TRUSTED_KEYS,
        &dt_mod_updater::DEV_PUBLIC_KEY,
    )
}

fn git(repo: &Path, args: &[&str]) -> Result<std::process::Output, ReleaseError> {
    Command::new("git")
        .args(args)
        .current_dir(repo)
        .output()
        .map_err(|error| ReleaseError::Git(error.to_string()))
}

/// Checks tag format, ancestry on `main_ref`, and the workspace version.
///
/// # Errors
/// Returns the first [`ReleaseError`] that blocks the release.
pub fn check_release(
    repo: &Path,
    tag: &str,
    sha: &str,
    main_ref: &str,
) -> Result<(), ReleaseError> {
    if !valid_tag(tag) {
        return Err(ReleaseError::InvalidTag(tag.to_owned()));
    }
    let ancestor = git(repo, &["merge-base", "--is-ancestor", sha, main_ref])?;
    match ancestor.status.code() {
        Some(0) => {}
        Some(1) => {
            return Err(ReleaseError::NotOnMain {
                sha: sha.to_owned(),
                main_ref: main_ref.to_owned(),
            });
        }
        _ => {
            return Err(ReleaseError::Git(
                String::from_utf8_lossy(&ancestor.stderr).trim().to_owned(),
            ));
        }
    }
    let manifest = git(repo, &["show", &format!("{sha}:Cargo.toml")])?;
    if !manifest.status.success() {
        return Err(ReleaseError::Git(
            String::from_utf8_lossy(&manifest.stderr).trim().to_owned(),
        ));
    }
    let text = String::from_utf8(manifest.stdout)
        .map_err(|error| ReleaseError::Manifest(error.to_string()))?;
    let table: toml::Table = text
        .parse()
        .map_err(|error: toml::de::Error| ReleaseError::Manifest(error.to_string()))?;
    let version = table
        .get("workspace")
        .and_then(|workspace| workspace.get("package"))
        .and_then(|package| package.get("version"))
        .and_then(toml::Value::as_str)
        .ok_or_else(|| ReleaseError::Manifest("missing workspace.package.version".to_owned()))?;
    if version != tag {
        return Err(ReleaseError::VersionMismatch {
            version: version.to_owned(),
            tag: tag.to_owned(),
        });
    }
    Ok(())
}
