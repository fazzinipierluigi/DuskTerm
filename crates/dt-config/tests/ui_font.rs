//! The interface font setting, apart from the terminal font.
#![allow(clippy::unwrap_used)]

use dt_config::Config;

#[test]
fn ui_font_setting_is_kept() {
    let config = Config::default();
    assert_eq!(
        config.appearance.ui_font, None,
        "absent means the system UI font"
    );
    let mut config = Config::default();
    config.appearance.ui_font = Some("Inter".to_owned());
    let text = toml::to_string(&config).unwrap();
    let back: Config = toml::from_str(&text).unwrap();
    assert_eq!(back.appearance.ui_font.as_deref(), Some("Inter"));
}

#[test]
fn terminal_font_unchanged() {
    let back: Config = toml::from_str("[terminal]\nfont_family = \"Fira Code\"\n").unwrap();
    assert_eq!(back.terminal.font_family.as_deref(), Some("Fira Code"));
    assert_eq!(back.appearance.ui_font, None);
}
