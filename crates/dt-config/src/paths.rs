//! Configuration directory lookup.

use std::path::PathBuf;

fn portable_dir() -> Option<PathBuf> {
    if !cfg!(windows) {
        return None;
    }
    let data = std::env::current_exe().ok()?.parent()?.join("data");
    data.is_dir().then_some(data)
}

/// Returns the directory holding the `DuskTerm` configuration.
///
/// `DUSKTERM_CONFIG_DIR` wins. On Windows, a `data` folder next to the executable enables portable mode.
#[must_use]
pub fn config_dir() -> PathBuf {
    if let Some(dir) = std::env::var_os("DUSKTERM_CONFIG_DIR") {
        return PathBuf::from(dir);
    }
    if let Some(dir) = portable_dir() {
        return dir;
    }
    let home = || std::env::var_os("HOME").map(PathBuf::from);
    let base = if cfg!(windows) {
        std::env::var_os("APPDATA").map(PathBuf::from)
    } else if cfg!(target_os = "macos") {
        home().map(|home| home.join("Library/Application Support"))
    } else {
        std::env::var_os("XDG_CONFIG_HOME")
            .map(PathBuf::from)
            .or_else(|| home().map(|home| home.join(".config")))
    };
    base.unwrap_or_else(std::env::temp_dir).join("duskterm")
}
