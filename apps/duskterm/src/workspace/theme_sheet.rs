//! Test-only dump of every built-in UI theme as the workspace resolves it, for the palette sheet.
//!
//! `DUSKTERM_THEME_DUMP=<file> cargo test -p duskterm --lib theme_sheet` writes the JSON; without
//! the variable the test only checks the resolution it would dump.

use super::theme_for;
use dt_config::{Config, SchemeMode};
use dt_core::theme::{FOLLOW_SCHEME, Theme, builtin_ui_themes};
use std::fmt::Write as _;

fn hex(color: u32) -> String {
    format!("\"#{color:06X}\"")
}

fn theme_json(theme: &Theme) -> String {
    let tokens = [
        ("background", theme.background),
        ("panel", theme.panel),
        ("chrome", theme.chrome),
        ("chrome_text", theme.chrome_text),
        ("active_tab", theme.active_tab()),
        ("foreground", theme.foreground),
        ("muted", theme.muted),
        ("accent", theme.accent),
        ("primary", theme.primary),
        ("success", theme.success),
        ("warning", theme.warning),
        ("error", theme.error),
        ("info", theme.info),
        ("violet", theme.violet),
        ("selected_bg", theme.selected_bg),
        ("selected_fg", theme.selected_fg),
        ("terminal_background", theme.terminal_background),
        ("terminal_foreground", theme.terminal_foreground),
        ("cursor", theme.cursor),
        ("cursor_text", theme.cursor_text),
        ("selection_bg", theme.selection_bg),
        ("selection_fg", theme.selection_fg),
    ];
    let mut out = String::from("{");
    for (name, color) in tokens {
        let _ = write!(out, "\"{name}\":{},", hex(color));
    }
    let ansi: Vec<String> = theme.ansi.iter().map(|&color| hex(color)).collect();
    let _ = write!(out, "\"ansi\":[{}]}}", ansi.join(","));
    out
}

/// Every UI theme name the dropdown lists, Follow first, against both system preferences and
/// both scheme modes that read it (the default fixed dark slot and Auto).
fn dump() -> String {
    let names: Vec<&str> = std::iter::once(FOLLOW_SCHEME)
        .chain(builtin_ui_themes().iter().map(|theme| theme.name.as_str()))
        .collect();
    let mut cases = Vec::new();
    for name in &names {
        for (mode, mode_name) in [(SchemeMode::Dark, "dark"), (SchemeMode::Auto, "auto")] {
            for system_dark in [false, true] {
                let mut config = Config::default();
                config.appearance.theme = (*name).to_owned();
                config.appearance.color_scheme_mode = mode;
                let light = mode == SchemeMode::Auto && !system_dark;
                let scheme = if light {
                    &config.appearance.light_color_scheme
                } else {
                    &config.appearance.color_scheme
                };
                let theme = theme_for(&config, system_dark, &[]);
                cases.push(format!(
                    "{{\"ui_theme\":\"{name}\",\"scheme_mode\":\"{mode_name}\",\"system\":\"{}\",\"scheme\":\"{scheme}\",\"tokens\":{}}}",
                    if system_dark { "dark" } else { "light" },
                    theme_json(&theme),
                ));
            }
        }
    }
    let default = Config::default();
    format!(
        "{{\"default_ui_theme\":\"{}\",\"default_scheme_mode\":\"{:?}\",\"default_dark_scheme\":\"{}\",\"default_light_scheme\":\"{}\",\"cases\":[\n{}\n]}}\n",
        default.appearance.theme,
        default.appearance.color_scheme_mode,
        default.appearance.color_scheme,
        default.appearance.light_color_scheme,
        cases.join(",\n"),
    )
}

/// Every UI theme against every built-in color scheme, in the dark slot and in the light slot,
/// for the settings explorer page. Which slot applies (mode Dark, Light, or Auto with the system
/// preference) is the page's own choice, as in `theme_for`.
fn explorer_dump() -> String {
    let names: Vec<&str> = std::iter::once(FOLLOW_SCHEME)
        .chain(builtin_ui_themes().iter().map(|theme| theme.name.as_str()))
        .collect();
    let schemes: Vec<&str> = dt_core::schemes::builtin_schemes()
        .iter()
        .map(|scheme| scheme.name)
        .collect();
    let mut cases = Vec::new();
    for name in &names {
        for scheme in &schemes {
            for (mode, slot) in [(SchemeMode::Dark, "dark"), (SchemeMode::Light, "light")] {
                let mut config = Config::default();
                config.appearance.theme = (*name).to_owned();
                config.appearance.color_scheme_mode = mode;
                (*scheme).clone_into(&mut config.appearance.color_scheme);
                (*scheme).clone_into(&mut config.appearance.light_color_scheme);
                let theme = theme_for(&config, mode == SchemeMode::Dark, &[]);
                cases.push(format!(
                    "[\"{name}\",\"{}\",\"{slot}\",{}]",
                    scheme.replace('"', "\\\""),
                    theme_json(&theme),
                ));
            }
        }
    }
    let default = Config::default();
    format!(
        "{{\"default_ui_theme\":\"{}\",\"default_dark_scheme\":\"{}\",\"default_light_scheme\":\"{}\",\"cases\":[\n{}\n]}}\n",
        default.appearance.theme,
        default.appearance.color_scheme,
        default.appearance.light_color_scheme,
        cases.join(",\n"),
    )
}

#[test]
fn theme_explorer() -> std::io::Result<()> {
    let json = explorer_dump();
    if let Some(path) = std::env::var_os("DUSKTERM_THEME_EXPLORER") {
        std::fs::write(path, json)?;
    }
    Ok(())
}

#[test]
fn theme_sheet() -> std::io::Result<()> {
    let json = dump();
    // Follow + every built-in theme, two modes, two system preferences.
    let themes = 1 + builtin_ui_themes().len();
    assert_eq!(json.matches("\"ui_theme\"").count(), themes * 2 * 2);
    if let Some(path) = std::env::var_os("DUSKTERM_THEME_DUMP") {
        std::fs::write(path, json)?;
    }
    Ok(())
}
