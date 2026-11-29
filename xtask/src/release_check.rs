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
    #[error("tag {0:?} is not X.Y.Z, X.Y.Z-aN, X.Y.Z-bN or X.Y.Z-rcN")]
    InvalidTag(String),
    #[error("commit {sha} is not an ancestor of {main_ref}: stable releases come from main")]
    NotOnMain { sha: String, main_ref: String },
    #[error("commit {sha} is not an ancestor of {develop_ref}: pre-releases come from develop")]
    NotOnDevelop { sha: String, develop_ref: String },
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

/// Returns whether `tag` is a release version: `X.Y.Z`, or a pre-release `X.Y.Z-aN`, `X.Y.Z-bN`
/// or `X.Y.Z-rcN`, with the updater's grammar (no `v`, no leading zeros).
#[must_use]
pub fn valid_tag(tag: &str) -> bool {
    tag.parse::<dt_mod_updater::Version>().is_ok()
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

/// Checks tag format, ancestry (stable tags on `main_ref`, pre-release tags on `develop_ref`),
/// and the workspace version.
///
/// # Errors
/// Returns the first [`ReleaseError`] that blocks the release.
pub fn check_release(
    repo: &Path,
    tag: &str,
    sha: &str,
    main_ref: &str,
    develop_ref: &str,
) -> Result<(), ReleaseError> {
    let Ok(version) = tag.parse::<dt_mod_updater::Version>() else {
        return Err(ReleaseError::InvalidTag(tag.to_owned()));
    };
    let branch = if version.is_prerelease() {
        develop_ref
    } else {
        main_ref
    };
    let ancestor = git(repo, &["merge-base", "--is-ancestor", sha, branch])?;
    match ancestor.status.code() {
        Some(0) => {}
        Some(1) if version.is_prerelease() => {
            return Err(ReleaseError::NotOnDevelop {
                sha: sha.to_owned(),
                develop_ref: develop_ref.to_owned(),
            });
        }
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
