//! The interface font: the system UI font unless the user picked one. The terminal keeps its own
//! font (`terminal.font_family`).
//!
//! GPUI resolves `.SystemUIFont` to the platform's UI font on Windows (Segoe UI, from the system
//! settings) and macOS (San Francisco). On Linux it means "IBM Plex Sans", often not installed,
//! so the desktop's own interface font is read instead, once, off the UI thread.

use gpui::{Font, SharedString};
use std::sync::RwLock;

/// GPUI's name for the platform UI font.
const SYSTEM: &str = ".SystemUIFont";

/// The family every interface text uses; set from the config and the system at start.
static FAMILY: RwLock<Option<SharedString>> = RwLock::new(None);

/// The family the system UI font resolves to on this platform, before the Linux desktop answers.
static SYSTEM_FAMILY: RwLock<Option<SharedString>> = RwLock::new(None);

/// The user's choice, else `system` (blank counts as no choice).
fn family_for<'a>(chosen: Option<&'a str>, system: &'a str) -> &'a str {
    chosen
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .unwrap_or(system)
}

/// The family in GNOME's `org.gnome.desktop.interface font-name`, as `gsettings get` prints it
/// (`'Cantarell 11'`): the name without its size.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn gnome_family(value: &str) -> Option<String> {
    let value = value.trim().trim_matches('\'');
    let name = match value.rsplit_once(' ') {
        Some((name, size)) if size.parse::<f32>().is_ok() => name,
        _ => value,
    };
    let name = name.trim();
    (!name.is_empty()).then(|| name.to_owned())
}

/// The family of `font=` in the `[General]` group of KDE's `kdeglobals`.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn kde_family(globals: &str) -> Option<String> {
    let mut general = false;
    for line in globals.lines().map(str::trim) {
        if line.starts_with('[') {
            general = line == "[General]";
        } else if general && let Some(value) = line.strip_prefix("font=") {
            let name = value.split(',').next().unwrap_or_default().trim();
            return (!name.is_empty()).then(|| name.to_owned());
        }
    }
    None
}

/// Whether `XDG_CURRENT_DESKTOP` names KDE, whose own setting then wins over a GNOME schema
/// that is often installed beside it with GNOME's default font.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
fn kde_first(current_desktop: &str) -> bool {
    current_desktop
        .split(':')
        .any(|desktop| desktop.eq_ignore_ascii_case("KDE"))
}

/// The Linux desktop's interface font: KDE's setting on KDE, else GNOME's, else the other one.
/// Blocking (it runs `gsettings`): call it off the UI thread.
#[cfg(target_os = "linux")]
pub(crate) fn desktop_family() -> Option<String> {
    let gnome = || {
        std::process::Command::new("gsettings")
            .args(["get", "org.gnome.desktop.interface", "font-name"])
            .stderr(std::process::Stdio::null())
            .output()
            .ok()
            .filter(|output| output.status.success())
            .and_then(|output| gnome_family(&String::from_utf8_lossy(&output.stdout)))
    };
    let kde = || {
        let dir = std::env::var_os("XDG_CONFIG_HOME")
            .map(std::path::PathBuf::from)
            .or_else(|| {
                std::env::var_os("HOME").map(|home| std::path::Path::new(&home).join(".config"))
            })?;
        kde_family(&std::fs::read_to_string(dir.join("kdeglobals")).ok()?)
    };
    let desktop = std::env::var("XDG_CURRENT_DESKTOP").unwrap_or_default();
    if kde_first(&desktop) {
        kde().or_else(gnome)
    } else {
        gnome().or_else(kde)
    }
}

/// Records the system UI font family the desktop reported (Linux).
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub(crate) fn set_system(family: Option<String>) {
    if let Ok(mut system) = SYSTEM_FAMILY.write() {
        *system = family.map(SharedString::from);
    }
}

/// Applies the config's interface font choice.
pub(crate) fn apply(config: &dt_config::Config) {
    let system = SYSTEM_FAMILY
        .read()
        .ok()
        .and_then(|system| system.clone())
        .unwrap_or_else(|| SharedString::from(SYSTEM));
    let family = family_for(config.appearance.ui_font.as_deref(), &system).to_owned();
    if let Ok(mut current) = FAMILY.write() {
        *current = Some(SharedString::from(family));
    }
}

/// The interface font family, for `.font_family(...)`.
pub(crate) fn family() -> SharedString {
    FAMILY
        .read()
        .ok()
        .and_then(|family| family.clone())
        .unwrap_or_else(|| SharedString::from(SYSTEM))
}

/// The interface font, for `.font(...)` on any interface text.
pub(crate) fn font() -> Font {
    gpui::font(family())
}

#[cfg(test)]
mod tests {
    use super::{family_for, gnome_family, kde_family, kde_first};

    #[test]
    fn gnome_font_name_parsing() {
        assert_eq!(
            gnome_family("'Cantarell 11'\n").as_deref(),
            Some("Cantarell")
        );
        assert_eq!(
            gnome_family("'Noto Sans Bold 10'").as_deref(),
            Some("Noto Sans Bold")
        );
        assert_eq!(gnome_family("'Ubuntu'").as_deref(), Some("Ubuntu"));
        assert_eq!(gnome_family("''"), None);
    }

    #[test]
    fn kde_font_parsing() {
        let globals = "[General]\nColorScheme=Breeze\nfont=Noto Sans,10,-1,5,50,0,0,0,0,0\n";
        assert_eq!(kde_family(globals).as_deref(), Some("Noto Sans"));
        assert_eq!(kde_family("[General]\n"), None);
        assert_eq!(kde_family("[WM]\nfont=Other,9\n"), None);
    }

    #[test]
    fn kde_desktop_reads_kde_first() {
        assert!(kde_first("KDE"));
        assert!(kde_first("ubuntu:KDE"));
        assert!(!kde_first("GNOME"));
        assert!(!kde_first("ubuntu:GNOME"));
        assert!(!kde_first(""));
    }

    #[test]
    fn ui_font_defaults_to_system() {
        assert_eq!(family_for(None, "Cantarell"), "Cantarell");
        assert_eq!(family_for(Some("Inter"), "Cantarell"), "Inter");
        assert_eq!(family_for(Some("  "), "Cantarell"), "Cantarell");
    }
}
