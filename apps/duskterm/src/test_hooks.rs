//! Environment hooks for the real-key flows in `spikes/baseline/`, the only place that reads a
//! `DUSKTERM_TEST_*` variable. They exist only with the `test-hooks` cargo feature, which is
//! never in `default`, release, kit or bench builds; build the flow binary with
//! `cargo build --profile flow -p duskterm --features test-hooks`. Without the feature [`var`]
//! is `None` and no environment variable is read.
//!
//! | Variable | Effect |
//! | --- | --- |
//! | `DUSKTERM_TEST_DUMP` | settings sidebar, page and row; profile selector rows |
//! | `DUSKTERM_TEST_TABS` | number of tabs after every change |
//! | `DUSKTERM_TEST_SCREEN` | the active pane's text |
//! | `DUSKTERM_TEST_BAR` | centers of the connection bar's buttons |
//! | `DUSKTERM_TEST_NOTICE` | SSH, tmux and containers notices |
//! | `DUSKTERM_TEST_CONTAINERS` | the containers list: `title|detail` per row |
//! | `DUSKTERM_TEST_HARNESS` | AI harnesses: list and settings rows, action rows, cards, what ran, hook events and launch plans |
//! | `DUSKTERM_TEST_NOTICES` | notices shown in a pane's corner (OSC 9 and 777, harness events) |
//! | `DUSKTERM_TEST_TMUX` | tmux control tabs: `name:panes` per tab, `gateway` while its pane shows |
//! | `DUSKTERM_TEST_AI_DUMP` | the AI conversation |
//! | `DUSKTERM_TEST_SYNC_DUMP` | config sync notices and the conflict diff |
//! | `DUSKTERM_TEST_GIST_API` | Gist API base URL, for the local `fake_gist` server |
//! | `DUSKTERM_TEST_OPEN_URL` | records URLs instead of opening a browser |
//! | `DUSKTERM_TEST_PICK` | answers file dialogs from a folder |
//! | `DUSKTERM_TEST_UPDATER_KEY` | hex public key the update feed is checked with, instead of the embedded one |
//! | `DUSKTERM_TEST_VERSION` | the version the updater reports, standing in for a newer binary after a restart |
//! | `DUSKTERM_TEST_UPDATER_DUMP` | updater events: start, check results, notices, restart |
//! | `DUSKTERM_TEST_PLUGINS_DUMP` | plugin installer events: fetches, confirmation cards, results |
//! | `DUSKTERM_TEST_STATS` | the stats bar: side, source, state, hidden, items, history and text |
//! | `DUSKTERM_TEST_STATS_LAYOUT` | bounds of the stats bar's items, the editor preview's and its controls |
//! | `DUSKTERM_TEST_STATS_EDITOR` | the stats bar editor: items, selection, keyboard place and mode |
//! | `DUSKTERM_TEST_LAYOUT` | bounds and inner padding of the containers drawn in the last frame |

use std::ffi::OsString;

/// The value of the hook `name`, always `None` without the `test-hooks` feature.
#[cfg(feature = "test-hooks")]
pub(crate) fn var(name: &str) -> Option<OsString> {
    debug_assert!(name.starts_with("DUSKTERM_TEST_"));
    std::env::var_os(name)
}

/// The value of the hook `name`, always `None` without the `test-hooks` feature.
#[cfg(not(feature = "test-hooks"))]
#[inline]
pub(crate) const fn var(_name: &str) -> Option<OsString> {
    None
}

/// After an update the flows restart the same binary, which cannot report a newer version by
/// itself: the restarted process is told the installed version. Nothing without the feature.
#[cfg(all(feature = "test-hooks", feature = "updater"))]
pub(crate) fn stand_in_version(command: &mut std::process::Command, version: &str) {
    command.env("DUSKTERM_TEST_VERSION", version);
}

/// After an update the flows restart the same binary, which cannot report a newer version by
/// itself: the restarted process is told the installed version. Nothing without the feature.
#[cfg(all(not(feature = "test-hooks"), feature = "updater"))]
#[inline]
pub(crate) const fn stand_in_version(_command: &mut std::process::Command, _version: &str) {}

#[cfg(test)]
mod tests {
    #[test]
    fn default_features_leave_hooks_out() {
        let manifest = include_str!("../Cargo.toml");
        let default = manifest
            .lines()
            .find(|line| line.starts_with("default = "))
            .unwrap_or_default();
        assert!(
            default.contains("\"sync\""),
            "no default feature list found"
        );
        assert!(!default.contains("test-hooks"), "{default}");
    }

    #[cfg(not(feature = "test-hooks"))]
    #[test]
    fn hooks_are_off_without_the_feature() {
        assert!(super::var("DUSKTERM_TEST_DUMP").is_none());
    }
}
