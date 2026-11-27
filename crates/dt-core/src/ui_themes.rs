//! Custom UI themes read from `<config dir>/themes/*.toml`, one theme per file.
//!
//! A file holds only the interface tokens of [`UiTheme`]: the terminal colors always come from
//! the color scheme, so a theme file cannot recolor the terminal. See `docs/ui-themes.md`.

use crate::i18n::{tr, tr_with};
use crate::theme::{FOLLOW_SCHEME, FOLLOW_SYSTEM, ThemeColor, UiTheme, dark_base, light_base};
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
    parse_ui_theme(&text)
}

/// Reads the text of one theme file, as [`load_ui_themes`] does.
///
/// # Errors
///
/// The reason the file is refused, translated: invalid TOML, an unknown `version`, a bad
/// color, a missing `name` or an unknown key.
pub fn parse_ui_theme(text: &str) -> Result<UiTheme, String> {
    let parsed: ThemeFile =
        toml::from_str(text).map_err(|error| error.message().trim().to_owned())?;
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

// The in-app theme editor: Settings > Window > Theme, "Customize…".

/// A color typed in the theme editor: `#RRGGBB` or `RRGGBB`, either case, spaces around it
/// ignored.
///
/// # Errors
///
/// "Invalid hex value", translated, for anything else.
pub fn parse_theme_hex(text: &str) -> Result<u32, String> {
    let text = text.trim();
    parse_color(text)
        .or_else(|| parse_color(&format!("#{text}")))
        .ok_or_else(|| tr("Invalid hex value").to_owned())
}

fn hex(color: u32) -> String {
    format!("\"#{:06X}\"", color & 0x00ff_ffff)
}

/// The text of a theme file holding every color of `theme`: format version 1 and the keys of
/// `docs/ui-themes.md`, with `base` set from the background so that keys added later come from
/// the matching Raccoon theme.
#[must_use]
pub fn theme_file_text(theme: &UiTheme) -> String {
    let name = toml::Value::String(theme.name.clone()).to_string();
    let base = if crate::theme::is_dark(theme.background) {
        "dark"
    } else {
        "light"
    };
    let colors = [
        ("background", theme.background),
        ("panel", theme.panel),
        ("chrome", theme.chrome),
        ("chrome_text", theme.chrome_text),
        ("text_muted", theme.muted),
        ("accent", theme.accent),
        ("primary", theme.primary),
        ("success", theme.success),
        ("warning", theme.warning),
        ("error", theme.error),
        ("info", theme.info),
        ("violet", theme.violet),
    ];
    let mut text = format!(
        "version = {THEME_FILE_VERSION}\n# Written by DuskTerm's theme editor.\nname = {name}\nbase = \"{base}\"\n"
    );
    for (key, color) in colors {
        text.push_str(key);
        text.push_str(" = ");
        text.push_str(&hex(color));
        text.push('\n');
    }
    text
}

/// The file name a theme is saved under: its name in lowercase ASCII letters and digits, other
/// characters as `-`.
fn file_stem(name: &str) -> String {
    let mut stem = String::new();
    for c in name.chars() {
        if c.is_ascii_alphanumeric() {
            stem.push(c.to_ascii_lowercase());
        } else if !stem.ends_with('-') {
            stem.push('-');
        }
    }
    let stem = stem.trim_matches('-');
    if stem.is_empty() {
        "theme".to_owned()
    } else {
        stem.to_owned()
    }
}

/// The file of `dir` that holds the custom theme `name`: the first by file name, as loading
/// picks it.
#[must_use]
pub fn theme_file_of(dir: &Path, name: &str) -> Option<PathBuf> {
    let mut files: Vec<PathBuf> = std::fs::read_dir(dir)
        .ok()?
        .filter_map(Result::ok)
        .map(|entry| entry.path())
        .filter(|path| is_theme_file(path) && path.is_file())
        .collect();
    files.sort();
    files
        .into_iter()
        .find(|file| load_file(file).is_ok_and(|theme| theme.name == name))
}

/// Writes `theme` to `dir`, creating it. `replacing` names the custom theme it was saved as
/// before: its file is rewritten, or replaced by the new name's file on a rename. A file that
/// holds another theme is never overwritten: the new one takes `<name>-2.toml` and so on.
///
/// # Errors
///
/// The folder or the file cannot be written.
pub fn save_ui_theme(
    dir: &Path,
    theme: &UiTheme,
    replacing: Option<&str>,
) -> Result<PathBuf, String> {
    let failed = |error: std::io::Error| {
        tr_with(
            "The theme could not be saved: {error}",
            &[("error", &error.to_string())],
        )
    };
    std::fs::create_dir_all(dir).map_err(failed)?;
    let old = replacing.and_then(|name| theme_file_of(dir, name));
    let stem = file_stem(&theme.name);
    let target = (1..=999)
        .map(|n| {
            dir.join(if n == 1 {
                format!("{stem}.toml")
            } else {
                format!("{stem}-{n}.toml")
            })
        })
        .find(|path| old.as_ref() == Some(path) || !path.exists())
        .unwrap_or_else(|| dir.join(format!("{stem}.toml")));
    // A temporary name the loader ignores, then one rename: the watcher never reads half a file.
    let temporary = dir.join(format!(".{stem}.toml.tmp"));
    std::fs::write(&temporary, theme_file_text(theme)).map_err(failed)?;
    std::fs::rename(&temporary, &target).map_err(|error| {
        let _ = std::fs::remove_file(&temporary);
        failed(error)
    })?;
    if let Some(old) = old.filter(|old| *old != target) {
        std::fs::remove_file(old).map_err(failed)?;
    }
    Ok(target)
}

/// Removes the file of the custom theme `name` and returns its path.
///
/// # Errors
///
/// No file holds that theme, or it cannot be removed.
pub fn delete_ui_theme(dir: &Path, name: &str) -> Result<PathBuf, String> {
    let file = theme_file_of(dir, name)
        .ok_or_else(|| tr_with("No theme file holds \"{name}\"", &[("name", name)]))?;
    std::fs::remove_file(&file).map_err(|error| {
        tr_with(
            "The theme could not be deleted: {error}",
            &[("error", &error.to_string())],
        )
    })?;
    Ok(file)
}

/// `"<name> copy"`, or `"<name> copy 2"` and so on when that is taken.
#[must_use]
pub fn copy_name(name: &str, taken: &[&str]) -> String {
    // A copy of a copy counts on: "Forest copy" gives "Forest copy 2", not "Forest copy copy".
    let unnumbered = name
        .rsplit_once(' ')
        .filter(|(_, n)| !n.is_empty() && n.bytes().all(|b| b.is_ascii_digit()))
        .map_or(name, |(rest, _)| rest);
    let suffix = tr_with("{name} copy", &[("name", "")]);
    let first = if !suffix.trim().is_empty() && unnumbered.ends_with(suffix.as_str()) {
        unnumbered.to_owned()
    } else {
        tr_with("{name} copy", &[("name", name)])
    };
    if !taken.contains(&first.as_str()) {
        return first;
    }
    (2..=taken.len() + 2)
        .map(|n| format!("{first} {n}"))
        .find(|candidate| !taken.contains(&candidate.as_str()))
        .unwrap_or(first)
}

/// The name a draft may be saved under, trimmed.
fn check_name(name: &str, custom: &[String], editing: Option<&str>) -> Result<String, String> {
    let name = name.trim();
    if name.is_empty() {
        return Err(tr("The theme needs a name").to_owned());
    }
    if name == FOLLOW_SCHEME || name == FOLLOW_SYSTEM {
        return Err(tr("This name is used by the Theme dropdown").to_owned());
    }
    if crate::theme::builtin_ui_themes()
        .iter()
        .any(|theme| theme.name == name)
    {
        return Err(tr("A built-in theme has this name").to_owned());
    }
    if Some(name) != editing && custom.iter().any(|other| other == name) {
        return Err(tr("Another custom theme has this name").to_owned());
    }
    Ok(name.to_owned())
}

/// The theme being edited in Settings.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ThemeDraft {
    pub theme: UiTheme,
    /// The custom theme this draft is saved as, `None` until the first save.
    pub editing: Option<String>,
}

impl ThemeDraft {
    /// A new custom theme with the colors of `source`, which may be a built-in theme (never
    /// edited in place), a custom one or the current look ([`UiTheme::from_resolved`]).
    /// `taken` are the names a copy may not take.
    #[must_use]
    pub fn copy_of(source: &UiTheme, taken: &[&str]) -> Self {
        let mut theme = source.clone();
        theme.name = copy_name(&source.name, taken);
        Self {
            theme,
            editing: None,
        }
    }

    /// Edits the saved custom theme `theme`.
    #[must_use]
    pub fn edit(theme: &UiTheme) -> Self {
        Self {
            theme: theme.clone(),
            editing: Some(theme.name.clone()),
        }
    }

    /// A new draft with these colors, not saved yet.
    #[must_use]
    pub fn duplicate(&self, taken: &[&str]) -> Self {
        Self::copy_of(&self.theme, taken)
    }

    /// Sets one color from the text of its hex field.
    ///
    /// # Errors
    ///
    /// The text is not a color; the draft is unchanged.
    pub fn set_hex(&mut self, color: ThemeColor, text: &str) -> Result<u32, String> {
        let value = parse_theme_hex(text)?;
        color.set(&mut self.theme, value);
        Ok(value)
    }

    /// Checks the name and writes the theme file in `dir`, replacing the file it was saved as
    /// before (a rename removes the old file). `custom` are the names of the custom themes.
    ///
    /// # Errors
    ///
    /// An empty name, the name of a built-in theme, of a dropdown entry or of another custom
    /// theme, or a file that cannot be written.
    pub fn save(&mut self, dir: &Path, custom: &[String]) -> Result<PathBuf, String> {
        let name = check_name(&self.theme.name, custom, self.editing.as_deref())?;
        self.theme.name = name;
        let file = save_ui_theme(dir, &self.theme, self.editing.as_deref())?;
        self.editing = Some(self.theme.name.clone());
        Ok(file)
    }
}

/// The custom themes with the draft in place of the theme it edits, first, so the window shows
/// the draft while it is edited.
#[must_use]
pub fn with_preview(custom: &[UiTheme], draft: &ThemeDraft) -> Vec<UiTheme> {
    std::iter::once(draft.theme.clone())
        .chain(
            custom
                .iter()
                .filter(|theme| {
                    theme.name != draft.theme.name
                        && Some(theme.name.as_str()) != draft.editing.as_deref()
                })
                .cloned(),
        )
        .collect()
}

/// Selects a saved theme: as the theme, or, while the theme follows the system, as the dark or
/// light theme (`dark` is whether the theme is dark). Nothing else of the configuration changes.
pub fn select_theme(appearance: &mut dt_config::Appearance, name: &str, dark: bool) {
    let slot = if appearance.theme != FOLLOW_SYSTEM {
        &mut appearance.theme
    } else if dark {
        &mut appearance.dark_theme
    } else {
        &mut appearance.light_theme
    };
    name.clone_into(slot);
}

/// A renamed theme keeps its places in the configuration.
pub fn rename_theme(appearance: &mut dt_config::Appearance, old: &str, new: &str) {
    for slot in [
        &mut appearance.theme,
        &mut appearance.dark_theme,
        &mut appearance.light_theme,
    ] {
        if slot == old {
            new.clone_into(slot);
        }
    }
}

/// A deleted theme's places in the configuration go back to their defaults.
pub fn forget_theme(appearance: &mut dt_config::Appearance, name: &str) {
    let defaults = dt_config::Appearance::default();
    if appearance.theme == name {
        appearance.theme = defaults.theme;
    }
    if appearance.dark_theme == name {
        appearance.dark_theme = defaults.dark_theme;
    }
    if appearance.light_theme == name {
        appearance.light_theme = defaults.light_theme;
    }
}
