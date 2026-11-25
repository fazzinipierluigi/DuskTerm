//! Color schemes.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_core::schemes::{builtin_schemes, find_scheme, parse_xrdb};
use dt_core::theme::Theme;

const SAMPLE: &str = "! comment\n*.foreground: #f8f8f2\n*.background: #1e1f29\n*.cursorColor: #bbbbbb\n\
*.color0: #000000\n*.color1: #ff5555\n*.color2: #50fa7b\n*.color3: #f1fa8c\n*.color4: #bd93f9\n*.color5: #ff79c6\n\
*.color6: #8be9fd\n*.color7: #bbbbbb\n*.color8: #555555\n*.color9: #ff5555\n*.color10: #50fa7b\n*.color11: #f1fa8c\n\
*.color12: #bd93f9\n*.color13: #ff79c6\n*.color14: #8be9fd\n*.color15: #ffffff\n";

#[test]
fn parses_xrdb_scheme() {
    let scheme = parse_xrdb("Dracula", SAMPLE).unwrap();
    assert_eq!(scheme.foreground, 0xf8_f8_f2);
    assert_eq!(scheme.background, 0x1e_1f_29);
    assert_eq!(scheme.cursor, 0xbb_bb_bb);
    assert_eq!(scheme.ansi[15], 0xff_ff_ff);
    assert!(parse_xrdb("Broken", "*.foreground: #ffffff").is_none());
}

#[test]
fn all_community_schemes_parse() {
    let schemes = builtin_schemes();
    assert!(schemes.len() >= 180, "{}", schemes.len());
    assert_eq!(schemes[0].name, "Dusk");
    assert!(find_scheme("Dracula").is_some());
    let mut names: Vec<_> = schemes.iter().map(|scheme| scheme.name).collect();
    names.sort_unstable();
    names.dedup();
    assert_eq!(names.len(), schemes.len());
}

#[test]
fn scheme_applies_to_theme() {
    let scheme = find_scheme("Dracula").unwrap();
    let theme = Theme::dusk().with_scheme(scheme);
    assert_eq!(theme.background, scheme.background);
    assert_eq!(theme.foreground, scheme.foreground);
    assert_eq!(theme.ansi, scheme.ansi);
    assert_eq!(theme.cursor, scheme.cursor);
    assert_ne!(theme.selection_bg, theme.background);
}

#[test]
fn dusk_scheme_matches_default_theme() {
    let theme = Theme::dusk().with_scheme(find_scheme("Dusk").unwrap());
    assert_eq!(theme, Theme::dusk());
}

#[test]
fn custom_schemes_come_first_and_are_shared() {
    use dt_config::{Config, CustomColorScheme};
    let hacker = CustomColorScheme {
        name: "Hacker".to_owned(),
        foreground: "#1DD361".to_owned(),
        background: "#000000".to_owned(),
        cursor: "#FFFFFF".to_owned(),
        colors: vec!["#D6DBE5".to_owned(); 16],
    };
    let mut config = Config::default();
    config.appearance.custom_color_schemes = vec![
        hacker.clone(),
        CustomColorScheme {
            name: "Broken".to_owned(),
            colors: vec!["blue".to_owned(); 16],
            ..hacker.clone()
        },
    ];
    let found = dt_core::schemes::find_scheme_in(&config, "Hacker").unwrap();
    assert_eq!((found.foreground, found.background), (0x1D_D3_61, 0));
    // The same scheme is allocated once, however often the configuration is read.
    assert!(std::ptr::eq(
        found,
        dt_core::schemes::find_scheme_in(&config, "Hacker").unwrap()
    ));
    assert_eq!(dt_core::schemes::custom_schemes(&config).len(), 1);
    assert!(dt_core::schemes::find_scheme_in(&config, "Brogrammer").is_some());
}
