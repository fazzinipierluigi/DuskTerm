//! The update check: when it is due, its settings, and one fetch of the signed feed.

use crate::manifest::{Artifact, TARGET, UpdateError, Version, pick, verify_with_any};
use ed25519_dalek::VerifyingKey;
use std::io::Read;
use std::time::Duration;

/// Seconds between two automatic checks.
pub const CHECK_INTERVAL: u64 = 86_400;

/// The largest manifest read; a real one is well under a kilobyte per target.
const MANIFEST_LIMIT: u64 = 64 * 1024;

/// How long the check waits for the next bytes of the feed.
const CHECK_TIMEOUT: Duration = Duration::from_secs(30);

/// Whether an automatic check is due: never checked, or [`CHECK_INTERVAL`] seconds ago or
/// more. A last check in the future means the clock went back, and checks again.
#[must_use]
pub const fn due(last_check: Option<u64>, now: u64) -> bool {
    match last_check {
        None => true,
        Some(last) => now < last || now - last >= CHECK_INTERVAL,
    }
}

/// `[module_settings.updater]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The manifest URL; empty turns every check off.
    pub url: String,
    /// Check once a day at start.
    pub check_on_start: bool,
    /// Unix seconds of the last completed check.
    pub last_check: Option<u64>,
}

/// Reads the settings, with their defaults for missing or mistyped keys.
#[must_use]
pub fn settings_from(table: Option<&toml::Table>) -> Settings {
    let get = |key: &str| table.and_then(|table| table.get(key));
    Settings {
        url: get("url")
            .and_then(toml::Value::as_str)
            .map_or_else(String::new, |url| url.trim().to_owned()),
        check_on_start: get("check_on_start")
            .and_then(toml::Value::as_bool)
            .unwrap_or(true),
        last_check: get("last_check")
            .and_then(toml::Value::as_integer)
            .and_then(|seconds| u64::try_from(seconds).ok()),
    }
}

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available(Version),
    /// No feed URL: nothing was fetched.
    Disabled,
}

/// A check's result, with the artifact to download when an update is available.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Checked {
    pub result: CheckResult,
    pub artifact: Option<Artifact>,
}

/// The version this build reports, from the workspace version.
#[must_use]
pub fn current_version() -> Version {
    env!("CARGO_PKG_VERSION")
        .parse()
        .unwrap_or(Version::new(0, 0, 0))
}

/// Fetches the manifest at `url` and its signature at `<url>.sig`, verifies them with one of `keys`
/// and compares the version with `current`. Blocking: run it off the UI thread.
///
/// An empty `url` returns [`CheckResult::Disabled`] without creating a client or touching
/// the network.
///
/// # Errors
/// [`UpdateError::Http`] for network failures and stalls, [`UpdateError::Signature`] for a
/// signature that is not 64 bytes or does not verify, [`UpdateError::Manifest`] for a signed
/// manifest that is not valid.
pub fn check(url: &str, current: Version, keys: &[VerifyingKey]) -> Result<Checked, UpdateError> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(Checked {
            result: CheckResult::Disabled,
            artifact: None,
        });
    }
    let client = dt_http::Client::new();
    let bytes = fetch(&client, url, MANIFEST_LIMIT)?;
    let signature: [u8; 64] = fetch(&client, &format!("{url}.sig"), 64)?
        .try_into()
        .map_err(|_| UpdateError::Signature)?;
    let manifest = verify_with_any(&bytes, &signature, keys)?;
    Ok(match pick(&manifest, TARGET, current) {
        Some(artifact) => Checked {
            result: CheckResult::Available(manifest.version),
            artifact: Some(artifact.clone()),
        },
        None => Checked {
            result: CheckResult::UpToDate,
            artifact: None,
        },
    })
}

/// GETs up to `limit` bytes; a longer answer is refused rather than cut.
fn fetch(client: &dt_http::Client, url: &str, limit: u64) -> Result<Vec<u8>, UpdateError> {
    let http = |error: &dyn std::fmt::Display| UpdateError::Http(error.to_string());
    let body = client
        .get_stream(url, &[("accept-encoding", "identity")], CHECK_TIMEOUT)
        .map_err(|error| http(&error))?;
    let mut data = Vec::new();
    body.take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|error| http(&error))?;
    if data.len() as u64 > limit {
        return Err(UpdateError::Http(format!(
            "{url} is larger than {limit} bytes"
        )));
    }
    Ok(data)
}
