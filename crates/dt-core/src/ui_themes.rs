//! Custom UI themes read from `<config dir>/themes/*.toml`, one theme per file.
//!
//! A file holds only the interface tokens of [`UiTheme`]: the terminal colors always come from
//! the color scheme, so a theme file cannot recolor the terminal. See `docs/ui-themes.md`.

use crate::i18n::{tr, tr_with};
use crate::theme::{FOLLOW_SCHEME, FOLLOW_SYSTEM, UiTheme, dark_base, light_base};
use serde::Deserialize;
use std::path::{Path, PathBuf};

/// The theme file format version this build reads.
pub const THEME_FILE_VERSION: i64 = 1;

/// A theme file that was not loaded, and why.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeFileError {
    pub file: PathBuf,
    pub message: String,
}

/// The directory of custom UI theme files: `<config dir>/themes`.
#[must_use]
pub fn themes_dir() -> PathBuf {
    dt_config::config_dir().join("themes")
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ThemeFile {
    version: Option<i64>,
    name: Option<String>,
    base: Option<String>,
    background: Option<String>,
    panel: Option<String>,
    chrome: Option<String>,
    chrome_text: Option<String>,
    muted: Option<String>,
    /// The owner's name for `muted`; it wins when both are set.
    text_muted: Option<String>,
    accent: Option<String>,
    primary: Option<String>,
    success: Option<String>,
    warning: Option<String>,
    error: Option<String>,
    info: Option<String>,
    violet: Option<String>,
}

/// Reads every `*.toml` file of `dir` as a UI theme, sorted by name. Files that cannot be read
/// are reported one by one and the others still load. A missing directory gives two empty lists.
#[must_use]
pub fn load_ui_themes(dir: &Path) -> (Vec<UiTheme>, Vec<ThemeFileError>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return (Vec::new(), Vec::new());
    };
    let mut files: Vec<PathBuf> = entries
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_theme_file(path) && path.is_file())
        .collect();
    files.sort();
    let mut themes = Vec::new();
    let mut errors = Vec::new();
    for file in files {
        match load_file(&file) {
            Ok(theme) => themes.push(theme),
            Err(message) => errors.push(ThemeFileError { file, message }),
        }
    }
    themes.sort_by(|a, b| a.name.cmp(&b.name));
    (themes, errors)
}

/// Whether `path` names a theme file: a `.toml` extension.
#[must_use]
pub fn is_theme_file(path: &Path) -> bool {
    path.extension().is_some_and(|ext| ext == "toml")
}

fn load_file(file: &Path) -> Result<UiTheme, String> {
    let text = std::fs::read_to_string(file).map_err(|error| error.to_string())?;
    let parsed: ThemeFile =
        toml::from_str(&text).map_err(|error| error.message().trim().to_owned())?;
    match parsed.version {
        Some(THEME_FILE_VERSION) => {}
        Some(version) => {
            return Err(tr_with(
                "Unsupported theme file version {version}",
                &[("version", &version.to_string())],
            ));
        }
        None => return Err(tr("The theme file has no version").to_owned()),
    }
    let name = parsed.name.map(|name| name.trim().to_owned());
    let name = match name {
        Some(name) if !name.is_empty() && name != FOLLOW_SCHEME && name != FOLLOW_SYSTEM => name,
        _ => return Err(tr("The theme file needs a name").to_owned()),
    };
    let base = match parsed.base.as_deref() {
        None | Some("dark") => dark_base(),
        Some("light") => light_base(),
        Some(_) => return Err(tr("base must be \"dark\" or \"light\"").to_owned()),
    };
    let token = |key: &str, value: Option<&String>, fallback: u32| {
        value.map_or(Ok(fallback), |value| {
            parse_color(value).ok_or_else(|| format!("{key}: {}", tr("Invalid hex value")))
        })
    };
    Ok(UiTheme {
        name,
        background: token("background", parsed.background.as_ref(), base.background)?,
        panel: token("panel", parsed.panel.as_ref(), base.panel)?,
        chrome: token("chrome", parsed.chrome.as_ref(), base.chrome)?,
        chrome_text: token("chrome_text", parsed.chrome_text.as_ref(), base.chrome_text)?,
        muted: match parsed.text_muted.as_ref() {
            Some(value) => token("text_muted", Some(value), base.muted)?,
            None => token("muted", parsed.muted.as_ref(), base.muted)?,
        },
        accent: token("accent", parsed.accent.as_ref(), base.accent)?,
        primary: token("primary", parsed.primary.as_ref(), base.primary)?,
        success: token("success", parsed.success.as_ref(), base.success)?,
        warning: token("warning", parsed.warning.as_ref(), base.warning)?,
        error: token("error", parsed.error.as_ref(), base.error)?,
        info: token("info", parsed.info.as_ref(), base.info)?,
        violet: token("violet", parsed.violet.as_ref(), base.violet)?,
    })
}

/// `"#RRGGBB"`, either case.
fn parse_color(value: &str) -> Option<u32> {
    let hex = value.strip_prefix('#')?;
    if hex.len() != 6 || !hex.bytes().all(|byte| byte.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(hex, 16).ok()
}
