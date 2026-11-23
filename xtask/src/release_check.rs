//! Validates that a tag may be released from a given commit.

use std::path::Path;
use std::process::Command;
use thiserror::Error;

/// Why a release must not proceed.
#[derive(Debug, Error)]
pub enum ReleaseError {
    #[error("tag {0:?} does not match ^[0-9]+\\.[0-9]+\\.[0-9]+$")]
    InvalidTag(String),
    #[error("commit {sha} is not an ancestor of {main_ref}")]
    NotOnMain { sha: String, main_ref: String },
    #[error("Cargo.toml version {version} does not match tag {tag}")]
    VersionMismatch { version: String, tag: String },
    #[error("git failed: {0}")]
    Git(String),
    #[error("invalid Cargo.toml at the tagged commit: {0}")]
    Manifest(String),
}

/// Returns whether `tag` is exactly three dot-separated ASCII number groups.
#[must_use]
pub fn valid_tag(tag: &str) -> bool {
    let parts: Vec<&str> = tag.split('.').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|part| !part.is_empty() && part.bytes().all(|byte| byte.is_ascii_digit()))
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
