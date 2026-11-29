//! Update channels: which feed a build reads, and the module's default state.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_updater::{CANARY_FEED, Channel, STABLE_FEED, Version, settings_from};
use dt_module_api::Module as _;

fn version(text: &str) -> Version {
    text.parse().unwrap()
}

fn settings(text: &str) -> dt_mod_updater::Settings {
    let table: toml::Table = toml::from_str(text).unwrap();
    settings_from(Some(&table))
}

#[test]
fn stable_feed_url_for_stable_build() {
    let none = settings_from(None);
    assert_eq!(none.channel_for(version("0.1.0")), Channel::Stable);
    assert_eq!(none.feed_url(version("0.1.0")), STABLE_FEED);
    assert_eq!(
        STABLE_FEED,
        "https://github.com/fazzinipierluigi/DuskTerm/releases/latest/download/update.json"
    );
}

#[test]
fn prerelease_build_defaults_to_canary() {
    let none = settings_from(None);
    assert_eq!(none.channel_for(version("0.2.0-rc1")), Channel::Canary);
    assert_eq!(none.feed_url(version("0.2.0-rc1")), CANARY_FEED);
    assert_eq!(
        CANARY_FEED,
        "https://github.com/fazzinipierluigi/DuskTerm/releases/download/canary/update.json"
    );
}

#[test]
fn saved_channel_wins() {
    let stable = settings("channel = \"stable\"\n");
    assert_eq!(stable.feed_url(version("0.2.0-rc1")), STABLE_FEED);
    let canary = settings("channel = \"canary\"\n");
    assert_eq!(canary.feed_url(version("0.1.0")), CANARY_FEED);
    assert_eq!(Channel::Canary.as_str(), "canary");
    assert_eq!(Channel::Stable.as_str(), "stable");
}

#[test]
fn unknown_channel_reads_as_unset() {
    let nightly = settings("channel = \"nightly\"\n");
    assert_eq!(nightly.channel, None);
    assert_eq!(nightly.feed_url(version("0.1.0")), STABLE_FEED);
}

#[test]
fn url_override_wins() {
    let custom = settings("channel = \"canary\"\nurl = \" http://127.0.0.1:9/feed.json \"\n");
    assert_eq!(
        custom.feed_url(version("0.1.0")),
        "http://127.0.0.1:9/feed.json"
    );
}

#[test]
fn updater_is_on_by_default() {
    assert!(dt_mod_updater::MODULE.manifest().default_enabled);
}
