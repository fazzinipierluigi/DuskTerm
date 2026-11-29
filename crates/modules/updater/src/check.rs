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

/// The stable channel's feed: the newest final release.
pub const STABLE_FEED: &str =
    "https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/update.json";

/// The canary channel's feed: the newest release, pre-releases included.
pub const CANARY_FEED: &str =
    "https://github.com/fazzinipierluigi/DuskTerm/releases/download/canary/update.json";

/// Which releases a build updates to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Channel {
    /// Final releases only.
    Stable,
    /// Also release candidates, alpha and beta builds.
    Canary,
}

impl Channel {
    /// The value stored in the settings.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Stable => "stable",
            Self::Canary => "canary",
        }
    }

    /// This channel's feed URL.
    #[must_use]
    pub const fn feed(self) -> &'static str {
        match self {
            Self::Stable => STABLE_FEED,
            Self::Canary => CANARY_FEED,
        }
    }
}

/// `[module_settings.updater]`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Settings {
    /// The channel the user chose; `None` when never chosen (or not a known channel).
    pub channel: Option<Channel>,
    /// A feed URL that replaces the channel's, for tests and mirrors; empty when unused.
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
        channel: match get("channel").and_then(toml::Value::as_str) {
            Some("stable") => Some(Channel::Stable),
            Some("canary") => Some(Channel::Canary),
            _ => None,
        },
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

impl Settings {
    /// The channel in use: the saved one, else canary for a pre-release build (people testing a
    /// release candidate keep getting the next one), else stable.
    #[must_use]
    pub fn channel_for(&self, current: Version) -> Channel {
        self.channel.unwrap_or(if current.is_prerelease() {
            Channel::Canary
        } else {
            Channel::Stable
        })
    }

    /// The feed to check: the URL override when set, else the channel's feed.
    #[must_use]
    pub fn feed_url(&self, current: Version) -> String {
        if self.url.is_empty() {
            self.channel_for(current).feed().to_owned()
        } else {
            self.url.clone()
        }
    }
}

/// What a check found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CheckResult {
    UpToDate,
    Available(Version),
    /// An empty feed URL: nothing was fetched.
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
/// and compares the version with `current`. Blocking: run it off the UI thread. A pre-release counts as an update only with
/// `allow_prerelease` (the canary channel): a stable-channel build never takes one, whatever the
/// feed says.
///
/// An empty `url` returns [`CheckResult::Disabled`] without creating a client or touching
/// the network.
///
/// # Errors
/// [`UpdateError::Http`] for network failures and stalls, [`UpdateError::Signature`] for a
/// signature that is not 64 bytes or does not verify, [`UpdateError::Manifest`] for a signed
/// manifest that is not valid.
pub fn check(
    url: &str,
    current: Version,
    keys: &[VerifyingKey],
    allow_prerelease: bool,
) -> Result<Checked, UpdateError> {
    let url = url.trim();
    if url.is_empty() {
        return Ok(Checked {
            result: CheckResult::Disabled,
            artifact: None,
        });
    }
    let client = dt_http::Client::new();
    // A channel with no release yet has no feed: nothing to update to.
    let Some(bytes) = fetch(&client, url, MANIFEST_LIMIT)? else {
        return Ok(Checked {
            result: CheckResult::UpToDate,
            artifact: None,
        });
    };
    let signature: [u8; 64] = fetch(&client, &format!("{url}.sig"), 64)?
        .ok_or(UpdateError::Signature)?
        .try_into()
        .map_err(|_| UpdateError::Signature)?;
    let manifest = verify_with_any(&bytes, &signature, keys)?;
    if manifest.version.is_prerelease() && !allow_prerelease {
        return Ok(Checked {
            result: CheckResult::UpToDate,
            artifact: None,
        });
    }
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

/// GETs up to `limit` bytes; a longer answer is refused rather than cut. `None` when the server
/// answers 404.
fn fetch(client: &dt_http::Client, url: &str, limit: u64) -> Result<Option<Vec<u8>>, UpdateError> {
    let http = |error: &dyn std::fmt::Display| UpdateError::Http(error.to_string());
    let body = match client.get_stream(url, &[("accept-encoding", "identity")], CHECK_TIMEOUT) {
        Ok(body) => body,
        Err(dt_http::HttpError::Status { status: 404, .. }) => return Ok(None),
        Err(error) => return Err(http(&error)),
    };
    let mut data = Vec::new();
    body.take(limit + 1)
        .read_to_end(&mut data)
        .map_err(|error| http(&error))?;
    if data.len() as u64 > limit {
        return Err(UpdateError::Http(format!(
            "{url} is larger than {limit} bytes"
        )));
    }
    Ok(Some(data))
}
