//! Default palette.
#![allow(clippy::unreadable_literal, clippy::unwrap_used)]

use dt_core::theme::{Theme, contrast_ratio, ensure_contrast};

#[test]
fn dusk_text_meets_wcag_aa() {
    let theme = Theme::dusk();
    for (name, fg, bg) in [
        ("foreground", theme.foreground, theme.background),
        ("muted", theme.muted, theme.background),
        ("accent", theme.accent, theme.background),
        ("panel", theme.foreground, theme.panel),
        ("selection", theme.selection_fg, theme.selection_bg),
        ("cursor", theme.cursor_text, theme.cursor),
    ] {
        assert!(
            contrast_ratio(fg, bg) >= 4.5,
            "{name}: {}",
            contrast_ratio(fg, bg)
        );
    }
    for index in (1..8).chain(9..16) {
        assert!(
            contrast_ratio(theme.ansi[index], theme.background) >= 4.5,
            "ansi {index}"
        );
    }
}

#[test]
fn accent_follows_the_scheme_brightness() {
    use dt_core::schemes::find_scheme;
    for name in ["Tabby Default", "Tabby Default Light"] {
        let scheme = find_scheme(name).unwrap();
        let theme = Theme::dusk().with_scheme(scheme);
        // Text on the accent (buttons, toggles) uses the background color, so both ways count.
        assert!(
            contrast_ratio(theme.accent, theme.background) >= 4.5,
            "{name}"
        );
    }
}

#[test]
fn contrast_of_black_on_white_is_21() {
    assert!((contrast_ratio(0x000000, 0xffffff) - 21.0).abs() < 0.01);
}

#[test]
fn xterm_256_palette() {
    let theme = Theme::dusk();
    assert_eq!(theme.indexed(1), theme.ansi[1]);
    assert_eq!(theme.indexed(16), 0x000000);
    assert_eq!(theme.indexed(196), 0xff0000);
    assert_eq!(theme.indexed(231), 0xffffff);
    assert_eq!(theme.indexed(232), 0x080808);
    assert_eq!(theme.indexed(255), 0xeeeeee);
}

fn lightness(color: u32) -> f32 {
    let channels = [(color >> 16) & 0xff, (color >> 8) & 0xff, color & 0xff];
    let max = channels.iter().max().copied().unwrap_or(0);
    let min = channels.iter().min().copied().unwrap_or(0);
    f32::from(u16::try_from(max + min).unwrap_or(0)) / 510.0
}

#[test]
fn chrome_is_darker_than_a_dark_background() {
    let theme = Theme::dusk();
    let ratio = lightness(theme.chrome) / lightness(theme.background);
    assert!((ratio - 0.5625).abs() < 0.03, "ratio {ratio}");
    assert!(lightness(theme.chrome_text) < lightness(theme.foreground));
    assert!(contrast_ratio(theme.chrome_text, theme.chrome) >= 4.5);
}

#[test]
fn chrome_is_lighter_than_a_light_background() {
    let light = dt_core::schemes::Scheme {
        name: "Light test",
        foreground: 0x202020,
        background: 0xd0d0d0,
        cursor: 0x202020,
        ansi: Theme::dusk().ansi,
    };
    let theme = Theme::dusk().with_scheme(&light);
    assert!(lightness(theme.chrome) > lightness(theme.background));
    assert!(lightness(theme.chrome_text) > lightness(theme.foreground));
    assert!(contrast_ratio(theme.chrome_text, theme.chrome) >= 4.5);
}

#[test]
fn ensure_contrast_lifts_dim_text_to_the_ratio() {
    let (bg, dark_grey) = (0x1e1e1e, 0x3a3a3a);
    let lifted = ensure_contrast(dark_grey, bg, 4.0);
    assert!(contrast_ratio(lifted, bg) >= 4.0, "{lifted:06x}");
    // Light backgrounds darken the text instead.
    let darkened = ensure_contrast(0xdddddd, 0xffffff, 4.5);
    assert!(contrast_ratio(darkened, 0xffffff) >= 4.5, "{darkened:06x}");
    assert!(darkened < 0xdddddd);
}

#[test]
fn ensure_contrast_keeps_readable_colors_and_ratio_one() {
    assert_eq!(ensure_contrast(0xffffff, 0x000000, 4.0), 0xffffff);
    assert_eq!(ensure_contrast(0x3a3a3a, 0x1e1e1e, 1.0), 0x3a3a3a);
    // Hidden text (fg equal to bg) stays hidden.
    assert_eq!(ensure_contrast(0x1e1e1e, 0x1e1e1e, 4.0), 0x1e1e1e);
}

#[test]
fn generated_palette_replaces_cube_and_ramp_only() {
    let theme = Theme::dusk().with_generated_palette(false);
    assert_eq!(theme.indexed(1), theme.ansi[1]);
    // Index 16 is the background corner of the generated cube, not xterm's black.
    assert_eq!(theme.indexed(16), theme.background);
    assert_eq!(theme.indexed(231), theme.foreground);
    assert_ne!(theme.indexed(232), 0x08_0808);
}

#[test]
fn tabby_default_schemes_are_built_in() {
    use dt_core::schemes::{builtin_schemes, find_scheme};
    assert_eq!(find_scheme("Tabby Default").unwrap().background, 0x17_1717);
    assert_eq!(
        find_scheme("Tabby Default Light").unwrap().background,
        0xff_ffff
    );
    let names: Vec<&str> = builtin_schemes().iter().take(3).map(|s| s.name).collect();
    assert_eq!(names, ["Dusk", "Tabby Default", "Tabby Default Light"]);
}

#[test]
fn fixed_theme_keeps_chrome_across_schemes() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::ui_theme;
    let dark = find_scheme("Tabby Default").unwrap();
    let light = find_scheme("Tabby Default Light").unwrap();
    let a = ui_theme("Dusk", &[], dark, true);
    let b = ui_theme("Dusk", &[], light, false);
    assert_eq!(a.chrome, b.chrome);
    assert_eq!(a.panel, b.panel);
    assert_ne!(a.ansi, b.ansi);
    // The terminal colors still come from the scheme.
    assert_eq!(b.terminal_background, light.background);
    assert_eq!(b.terminal_foreground, light.foreground);
    assert_eq!(b.cursor, light.cursor);
    let light_theme = ui_theme("Dusk Light", &[], dark, true);
    assert_ne!(light_theme.chrome, a.chrome);
    assert_ne!(light_theme.chrome, Theme::dusk().with_scheme(dark).chrome);
}

#[test]
fn follow_scheme_is_todays_theme() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{FOLLOW_SCHEME, ui_theme};
    for name in ["Dusk", "Tabby Default", "Tabby Default Light", "Dracula"] {
        let scheme = find_scheme(name).unwrap();
        assert_eq!(
            ui_theme(FOLLOW_SCHEME, &[], scheme, true),
            Theme::dusk().with_scheme(scheme),
            "{name}"
        );
    }
}

#[test]
fn unknown_theme_falls_back() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::ui_theme;
    let scheme = find_scheme("Tabby Default").unwrap();
    assert_eq!(
        ui_theme("Some plugin theme", &[], scheme, true),
        Theme::dusk().with_scheme(scheme)
    );
}

#[test]
fn custom_theme_is_found_before_builtins() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{UiTheme, builtin_ui_themes, ui_theme};
    let names: Vec<&str> = builtin_ui_themes()
        .iter()
        .map(|t| t.name.as_str())
        .collect();
    assert_eq!(names, ["Dusk", "Dusk Light"]);
    let custom = UiTheme {
        name: "Dusk".to_owned(),
        background: 0x010101,
        panel: 0x020202,
        chrome: 0x030303,
        chrome_text: 0xf0f0f0,
        muted: 0x808080,
        accent: 0xff0000,
    };
    let scheme = find_scheme("Tabby Default").unwrap();
    let theme = ui_theme("Dusk", std::slice::from_ref(&custom), scheme, true);
    assert_eq!(
        (
            theme.background,
            theme.panel,
            theme.chrome,
            theme.chrome_text,
            theme.muted,
            theme.accent
        ),
        (0x010101, 0x020202, 0x030303, 0xf0f0f0, 0x808080, 0xff0000)
    );
}

#[test]
fn builtin_themes_copy_todays_chrome() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::builtin_ui_themes;
    let chrome = |t: &Theme| {
        (
            t.background,
            t.panel,
            t.chrome,
            t.chrome_text,
            t.muted,
            t.accent,
        )
    };
    let fixed = |t: &dt_core::theme::UiTheme| {
        (
            t.background,
            t.panel,
            t.chrome,
            t.chrome_text,
            t.muted,
            t.accent,
        )
    };
    let themes = builtin_ui_themes();
    assert_eq!(fixed(&themes[0]), chrome(&Theme::dusk()));
    let light = Theme::dusk().with_scheme(find_scheme("Tabby Default Light").unwrap());
    assert_eq!(fixed(&themes[1]), chrome(&light));
}

#[test]
fn fixed_theme_text_is_readable_and_terminal_keeps_the_scheme() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{builtin_ui_themes, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    let light = &builtin_ui_themes()[1];
    let theme = ui_theme("Dusk Light", &[], scheme, true);
    // Interface text comes from the theme, readable on its own panel and background.
    assert_eq!(theme.foreground, light.chrome_text);
    assert!(contrast_ratio(theme.foreground, theme.panel) >= 3.0);
    assert!(contrast_ratio(theme.foreground, theme.background) >= 4.5);
    assert!(contrast_ratio(theme.muted, theme.background) >= 3.0);
    // The terminal keeps the scheme's colors.
    assert_eq!(theme.terminal_background, scheme.background);
    assert_eq!(theme.terminal_foreground, scheme.foreground);
    assert_eq!(theme.ansi, scheme.ansi);
    assert_eq!(theme.cursor, scheme.cursor);
}
