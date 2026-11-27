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
    assert_eq!(names, ["Dusk", "Dusk Term", "Dusk Raccoon"]);
    // Tabby's defaults follow Dusk and the nine UI theme schemes.
    assert_eq!(builtin_schemes()[10].name, "Tabby Default");
}

#[test]
fn fixed_theme_keeps_chrome_across_schemes() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::ui_theme;
    let dark = find_scheme("Tabby Default").unwrap();
    let light = find_scheme("Tabby Default Light").unwrap();
    let a = ui_theme("Dusk Raccoon", &[], dark, true);
    let b = ui_theme("Dusk Raccoon", &[], light, false);
    assert_eq!(a.chrome, b.chrome);
    assert_eq!(a.panel, b.panel);
    assert_ne!(a.ansi, b.ansi);
    // The terminal colors still come from the scheme.
    assert_eq!(b.terminal_background, light.background);
    assert_eq!(b.terminal_foreground, light.foreground);
    assert_eq!(b.cursor, light.cursor);
    let light_theme = ui_theme("Light Raccoon", &[], dark, true);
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
    let custom = UiTheme {
        name: "Dusk Raccoon".to_owned(),
        background: 0x010101,
        panel: 0x020202,
        chrome: 0x030303,
        chrome_text: 0xf0f0f0,
        muted: 0x808080,
        accent: 0xff0000,
        ..builtin_ui_themes()[0].clone()
    };
    let scheme = find_scheme("Tabby Default").unwrap();
    let theme = ui_theme("Dusk Raccoon", std::slice::from_ref(&custom), scheme, true);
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

/// The owner's themes, in the order of the owner's table: background, surface, primary, accent,
/// text, success, warning, error, info, text muted, with the muted, warning and success values
/// raised on 2026-11-27. Dusk Term (2026-11-27) comes first, then the
/// eight of 2026-11-26.
const OWNER_THEMES: [(&str, [u32; 10]); 9] = [
    (
        "Dusk Term",
        [
            0x131313, 0x242424, 0x1D4669, 0x1D4669, 0xD6DBE5, 0x6EE7B7, 0xFCD34D, 0xF87171,
            0x7DD3FC, 0x74767B,
        ],
    ),
    (
        "Dusk Raccoon",
        [
            0x0A1924, 0x113E5D, 0x4EA8DE, 0x95FEA2, 0xE2EDF5, 0x6EE7B7, 0xFCD34D, 0xF87171,
            0x7DD3FC, 0x87A9C2,
        ],
    ),
    (
        "Light Raccoon",
        [
            0xF4F8FA, 0xE3EEF5, 0x113E5D, 0x15803D, 0x0F2537, 0x117B38, 0xA15804, 0xDC2626,
            0x0284C7, 0x526E84,
        ],
    ),
    (
        "Charcoal",
        [
            0x1C1B19, 0x262522, 0xD4A373, 0x8AB17D, 0xDFDCD6, 0x8AB17D, 0xE9C46A, 0xE07A5F,
            0x7F9EB2, 0x969188,
        ],
    ),
    (
        "Warm Paper",
        [
            0xF5F2EB, 0xEAE5D9, 0x3D5A80, 0x588157, 0x2B2A27, 0x437050, 0x885F16, 0xBC4749,
            0x457B9D, 0x6A665E,
        ],
    ),
    (
        "Deep Raccoon",
        [
            0x0B1D2B, 0x113E5D, 0x6CB4E0, 0xB9A3F0, 0xD8E3EB, 0x7FD1A0, 0xE8C170, 0xF2848A,
            0x6FD0D8, 0x93A9BA,
        ],
    ),
    (
        "Shallow Raccoon",
        [
            0xF4F7F9, 0xE2EAF0, 0x113E5D, 0x6B45B8, 0x16293A, 0x1C6E43, 0x8A5700, 0xB0262C,
            0x0B6A80, 0x4C6376,
        ],
    ),
    (
        "Focus Dark",
        [
            0x1C2026, 0x252B33, 0x86B3CC, 0xCDAA80, 0xC8CED5, 0x93BF98, 0xD6B470, 0xDB8E8E,
            0xA3ADE0, 0x8F98A2,
        ],
    ),
    (
        "Focus Light",
        [
            0xF3EFE6, 0xE7E1D4, 0x2E5A78, 0x8A4F33, 0x2C3036, 0x3B6E48, 0x7A5712, 0x9E3B3B,
            0x4A5FA0, 0x5C6066,
        ],
    ),
];

#[test]
fn owner_themes_are_builtin() {
    use dt_core::theme::builtin_ui_themes;
    let themes = builtin_ui_themes();
    let names: Vec<&str> = themes.iter().map(|t| t.name.as_str()).collect();
    let owner: Vec<&str> = OWNER_THEMES.iter().map(|(name, _)| *name).collect();
    assert_eq!(names, owner);
    for (theme, (name, colors)) in themes.iter().zip(OWNER_THEMES) {
        // The window, the tab bar and the title bar all take the owner's background.
        assert_eq!(
            [
                theme.background,
                theme.panel,
                theme.primary,
                theme.accent,
                theme.chrome_text,
                theme.success,
                theme.warning,
                theme.error,
                theme.info,
                theme.muted,
            ],
            colors,
            "{name}"
        );
        assert_eq!(theme.chrome, theme.background, "{name}");
    }
}

#[test]
fn text_contrast_is_readable() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{builtin_ui_themes, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    let mut low = Vec::new();
    for fixed in builtin_ui_themes() {
        let theme = ui_theme(&fixed.name, &[], scheme, true);
        for (what, fg, bg, min) in [
            (
                "text on background",
                theme.foreground,
                theme.background,
                4.5,
            ),
            ("text on surface", theme.foreground, theme.panel, 4.5),
            ("muted on background", theme.muted, theme.background, 3.0),
            ("muted on surface", theme.muted, theme.panel, 3.0),
        ] {
            let ratio = contrast_ratio(fg, bg);
            if ratio < min {
                low.push(format!("{}: {what} {ratio:.2}", fixed.name));
            }
        }
    }
    assert!(low.is_empty(), "owner values below WCAG: {low:?}");
}

#[test]
fn dusk_term_is_the_default() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::ui_theme;
    // The owner's default (2026-11-27).
    assert_eq!(dt_config::DEFAULT_UI_THEME, "Dusk Term");
    assert_eq!(dt_config::Config::default().appearance.theme, "Dusk Term");
    let theme = ui_theme("Dusk Term", &[], find_scheme("Dusk").unwrap(), true);
    assert_eq!((theme.background, theme.chrome), (0x131313, 0x131313));
    assert_eq!((theme.panel, theme.active_tab()), (0x242424, 0x242424));
    assert_eq!((theme.selected_bg, theme.selected_fg), (0x1D4669, 0x131313));
}

#[test]
fn theme_file_bases_stay_the_raccoons() {
    use dt_core::theme::{dark_base, light_base};
    assert_eq!(dark_base().name, "Dusk Raccoon");
    assert_eq!(light_base().name, "Light Raccoon");
}

#[test]
fn old_names_migrate() {
    let mut config = dt_config::Config::default();
    for (old, new) in [
        ("Dusk", "Dusk Raccoon"),
        ("Dusk Light", "Light Raccoon"),
        ("Charcoal", "Charcoal"),
        ("Dusk Raccoon", "Dusk Raccoon"),
        ("Follow the color scheme", "Follow the color scheme"),
    ] {
        old.clone_into(&mut config.appearance.theme);
        config.sanitize();
        assert_eq!(config.appearance.theme, new, "{old}");
    }
}

#[test]
fn semantic_colors_follow_theme() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::ui_theme;
    let scheme = find_scheme("Dusk").unwrap();
    let dark = ui_theme("Dusk Raccoon", &[], scheme, true);
    let light = ui_theme("Light Raccoon", &[], scheme, true);
    assert_eq!(
        [
            dark.primary,
            dark.success,
            dark.warning,
            dark.error,
            dark.info
        ],
        [0x4EA8DE, 0x6EE7B7, 0xFCD34D, 0xF87171, 0x7DD3FC]
    );
    assert_eq!(
        [
            light.primary,
            light.success,
            light.warning,
            light.error,
            light.info
        ],
        [0x113E5D, 0x117B38, 0xA15804, 0xDC2626, 0x0284C7]
    );
    // Following the scheme, the semantic colors come from the matching base theme.
    let followed_dark = Theme::dusk().with_scheme(find_scheme("Tabby Default").unwrap());
    let followed_light = Theme::dusk().with_scheme(find_scheme("Tabby Default Light").unwrap());
    assert_eq!(followed_dark.error, dark.error);
    assert_eq!(followed_light.error, light.error);
    assert_eq!(Theme::dusk().success, dark.success);
}

#[test]
fn list_selection_follows_the_ui_theme() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{FOLLOW_SCHEME, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    // A fixed theme selects list items with its accent; the terminal keeps the scheme's selection.
    let fixed = ui_theme("Dusk Raccoon", &[], scheme, true);
    assert_eq!((fixed.selected_bg, fixed.selected_fg), (0x95FEA2, 0x0A1924));
    assert_eq!(
        fixed.selection_bg,
        Theme::dusk().with_scheme(scheme).selection_bg
    );
    let light = ui_theme("Light Raccoon", &[], scheme, true);
    assert_eq!((light.selected_bg, light.selected_fg), (0x15803D, 0xF4F8FA));
    // Following the scheme, lists use the scheme's selection, as before.
    let followed = ui_theme(FOLLOW_SCHEME, &[], scheme, true);
    assert_eq!(
        (followed.selected_bg, followed.selected_fg),
        (followed.selection_bg, followed.selection_fg)
    );
}

#[test]
fn fixed_theme_text_is_readable_and_terminal_keeps_the_scheme() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{light_base, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    let light = light_base();
    let theme = ui_theme("Light Raccoon", &[], scheme, true);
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

#[test]
fn active_tab_stands_out_from_the_bar() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{FOLLOW_SCHEME, builtin_ui_themes, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    // A fixed theme's bar is its background: the active tab takes the surface.
    for fixed in builtin_ui_themes() {
        let theme = ui_theme(&fixed.name, &[], scheme, true);
        assert_eq!(theme.active_tab(), fixed.panel, "{}", fixed.name);
        assert_ne!(theme.active_tab(), theme.chrome, "{}", fixed.name);
    }
    // Following the scheme, Tabby's look: the active tab is the background over a darker bar.
    let followed = ui_theme(
        FOLLOW_SCHEME,
        &[],
        find_scheme("Tabby Default").unwrap(),
        true,
    );
    assert_eq!(followed.active_tab(), followed.background);
}

/// The ten owner colors of a built-in theme, in the owner's table order.
fn owner_row(theme: &dt_core::theme::UiTheme) -> [u32; 10] {
    [
        theme.background,
        theme.panel,
        theme.primary,
        theme.accent,
        theme.chrome_text,
        theme.success,
        theme.warning,
        theme.error,
        theme.info,
        theme.muted,
    ]
}

fn builtin(name: &str) -> &'static dt_core::theme::UiTheme {
    dt_core::theme::builtin_ui_themes()
        .iter()
        .find(|theme| theme.name == name)
        .unwrap()
}

#[test]
fn dusk_term_stays_as_the_owner_gave_it() {
    // Owner decision 1 of 2026-11-27: Dusk Term is kept exactly, below-threshold contrast accepted.
    let theme = builtin("Dusk Term");
    assert_eq!(
        owner_row(theme),
        [
            0x131313, 0x242424, 0x1D4669, 0x1D4669, 0xD6DBE5, 0x6EE7B7, 0xFCD34D, 0xF87171,
            0x7DD3FC, 0x74767B
        ]
    );
    assert_eq!(theme.violet, Theme::dusk().violet);
}

#[test]
fn status_colors_reach_aa_in_the_eight_themes() {
    for theme in dt_core::theme::builtin_ui_themes() {
        if theme.name == "Dusk Term" {
            continue;
        }
        for (what, color) in [
            ("muted", theme.muted),
            ("warning", theme.warning),
            ("success", theme.success),
        ] {
            for (on, bg) in [("background", theme.background), ("surface", theme.panel)] {
                let ratio = contrast_ratio(color, bg);
                assert!(ratio >= 4.5, "{}: {what} on {on} {ratio:.2}", theme.name);
            }
        }
    }
}

/// HSL hue in degrees and saturation of a color.
#[allow(clippy::cast_precision_loss, reason = "color channels")]
fn hue_saturation(color: u32) -> (f32, f32) {
    let [r, g, b] = [16, 8, 0].map(|shift| ((color >> shift) & 0xff) as f32 / 255.0);
    let (max, min) = (r.max(g).max(b), r.min(g).min(b));
    let delta = max - min;
    if delta == 0.0 {
        return (0.0, 0.0);
    }
    let light = f32::midpoint(max, min);
    let saturation = delta / (1.0 - (2.0 * light - 1.0).abs());
    let hue = if (max - r).abs() < f32::EPSILON {
        ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() < f32::EPSILON {
        (b - r) / delta + 2.0
    } else {
        (r - g) / delta + 4.0
    };
    (hue * 60.0, saturation)
}

#[test]
fn status_fixes_change_lightness_only() {
    // The owner's values of 2026-11-26 that were below 4.5:1.
    for (name, what, before) in [
        ("Dusk Raccoon", "muted", 0x7FA3BE),
        ("Light Raccoon", "success", 0x16A34A),
        ("Light Raccoon", "warning", 0xD97706),
        ("Light Raccoon", "muted", 0x56748B),
        ("Warm Paper", "success", 0x4A7C59),
        ("Warm Paper", "warning", 0xB57F1D),
        ("Warm Paper", "muted", 0x78736A),
    ] {
        let theme = builtin(name);
        let after = match what {
            "muted" => theme.muted,
            "success" => theme.success,
            _ => theme.warning,
        };
        assert_ne!(after, before, "{name} {what} was not raised");
        let (hue_before, sat_before) = hue_saturation(before);
        let (hue_after, sat_after) = hue_saturation(after);
        assert!((hue_before - hue_after).abs() < 3.0, "{name} {what} hue");
        assert!(
            (sat_before - sat_after).abs() < 0.05,
            "{name} {what} saturation"
        );
    }
}

#[test]
fn every_builtin_theme_has_a_readable_coordinated_scheme() {
    use dt_core::schemes::{find_scheme, theme_scheme};
    for theme in dt_core::theme::builtin_ui_themes() {
        let scheme = theme_scheme(&theme.name).unwrap();
        assert_eq!(scheme.background, theme.background, "{}", theme.name);
        // Selectable as any other scheme.
        assert_eq!(find_scheme(scheme.name), Some(scheme), "{}", theme.name);
        let fg = contrast_ratio(scheme.foreground, scheme.background);
        assert!(fg >= 7.0, "{}: foreground {fg:.2}", theme.name);
        for (index, color) in scheme.ansi.iter().enumerate() {
            if index == 0 || index == 8 {
                continue;
            }
            let ratio = contrast_ratio(*color, scheme.background);
            assert!(ratio >= 3.0, "{}: ANSI {index} {ratio:.2}", theme.name);
        }
    }
}

#[test]
fn follow_the_ui_theme_resolves_the_coordinated_scheme() {
    use dt_core::schemes::theme_scheme;
    use dt_core::theme::{FOLLOW_SCHEME, coordinated_scheme};
    let charcoal = coordinated_scheme("Charcoal", &[], false);
    assert_eq!(charcoal, *theme_scheme("Charcoal").unwrap());
    // Following the color scheme has no scheme of its own: Dusk Term's in the dark slot, Light
    // Raccoon's in the light one.
    assert_eq!(
        coordinated_scheme(FOLLOW_SCHEME, &[], false),
        *theme_scheme("Dusk Term").unwrap()
    );
    assert_eq!(
        coordinated_scheme(FOLLOW_SCHEME, &[], true),
        *theme_scheme("Light Raccoon").unwrap()
    );
    // A custom theme keeps its own background and text over its base's palette.
    let custom = dt_core::theme::UiTheme {
        name: "Mine".to_owned(),
        background: 0xFAFAF0,
        chrome_text: 0x202020,
        ..dt_core::theme::light_base().clone()
    };
    let mine = coordinated_scheme("Mine", std::slice::from_ref(&custom), false);
    assert_eq!((mine.background, mine.foreground), (0xFAFAF0, 0x202020));
    assert_eq!(mine.ansi, theme_scheme("Light Raccoon").unwrap().ansi);
}

#[test]
fn follow_the_ui_theme_is_the_default_scheme() {
    use dt_core::theme::FOLLOW_UI_THEME;
    let config = dt_config::Config::default();
    assert_eq!(config.appearance.color_scheme, FOLLOW_UI_THEME);
    assert_eq!(config.appearance.light_color_scheme, FOLLOW_UI_THEME);
    // A scheme saved by an earlier build is kept.
    let saved: dt_config::Config =
        toml::from_str("[appearance]\ncolor_scheme = \"Brogrammer\"\n").unwrap();
    assert_eq!(saved.appearance.color_scheme, "Brogrammer");
}

#[test]
fn follow_the_system_theme_picks_a_dark_and_a_light_theme() {
    use dt_core::theme::{FOLLOW_SYSTEM, effective_ui_theme};
    let mut appearance = dt_config::Config::default().appearance;
    assert_eq!(appearance.dark_theme, "Dusk Term");
    assert_eq!(appearance.light_theme, "Light Raccoon");
    FOLLOW_SYSTEM.clone_into(&mut appearance.theme);
    assert_eq!(effective_ui_theme(&appearance, true), "Dusk Term");
    assert_eq!(effective_ui_theme(&appearance, false), "Light Raccoon");
    "Charcoal".clone_into(&mut appearance.dark_theme);
    "Focus Light".clone_into(&mut appearance.light_theme);
    assert_eq!(effective_ui_theme(&appearance, true), "Charcoal");
    assert_eq!(effective_ui_theme(&appearance, false), "Focus Light");
    // Another theme ignores the system.
    "Warm Paper".clone_into(&mut appearance.theme);
    assert_eq!(effective_ui_theme(&appearance, true), "Warm Paper");
}

#[test]
fn follow_scheme_light_accent_is_light_raccoons() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::light_base;
    let light = Theme::dusk().with_scheme(find_scheme("Tabby Default Light").unwrap());
    assert_eq!(light.accent, light_base().accent);
    assert_eq!(light.accent, 0x15803D);
    assert_ne!(light.accent, light_base().primary);
}

#[test]
fn violet_is_a_readable_per_theme_token() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{builtin_ui_themes, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    let mut seen = Vec::new();
    for fixed in builtin_ui_themes() {
        let ratio = contrast_ratio(fixed.violet, fixed.panel);
        assert!(ratio >= 4.5, "{}: violet on surface {ratio:.2}", fixed.name);
        assert!(
            !seen.contains(&fixed.violet),
            "{}: violet repeated",
            fixed.name
        );
        seen.push(fixed.violet);
        assert_eq!(
            ui_theme(&fixed.name, &[], scheme, true).violet,
            fixed.violet
        );
    }
    // Following a light scheme, the violet is Light Raccoon's, readable on light surfaces.
    let light = Theme::dusk().with_scheme(find_scheme("Tabby Default Light").unwrap());
    assert_eq!(light.violet, dt_core::theme::light_base().violet);
}

#[test]
fn follow_scheme_muted_reaches_aa_on_light_schemes() {
    use dt_core::schemes::{builtin_schemes, find_scheme};
    use dt_core::theme::ACCENT_LIGHT;
    let mut light = 0;
    for scheme in builtin_schemes() {
        let theme = Theme::dusk().with_scheme(scheme);
        // A light scheme takes the light accent.
        if theme.accent != ACCENT_LIGHT {
            continue;
        }
        light += 1;
        for (surface, bg) in [("background", theme.background), ("panel", theme.panel)] {
            let ratio = contrast_ratio(theme.muted, bg);
            assert!(
                ratio >= 4.5,
                "{}: muted {:06X} on {surface} {ratio:.2}",
                scheme.name,
                theme.muted
            );
        }
    }
    assert!(light > 0, "no light scheme checked");
    // Tabby Default Light gave 3.8:1 before.
    let tabby = Theme::dusk().with_scheme(find_scheme("Tabby Default Light").unwrap());
    assert!(contrast_ratio(tabby.muted, tabby.background) >= 4.5);
    // Dark schemes keep the mix that already reads.
    let dark = find_scheme("Tabby Default").unwrap();
    let followed = Theme::dusk().with_scheme(dark);
    assert!(contrast_ratio(followed.muted, followed.background) >= 4.5);
}

#[test]
fn selected_item_text_reaches_aa_except_dusk_term() {
    use dt_core::schemes::find_scheme;
    use dt_core::theme::{builtin_ui_themes, ui_theme};
    let scheme = find_scheme("Dusk").unwrap();
    for fixed in builtin_ui_themes() {
        let theme = ui_theme(&fixed.name, &[], scheme, true);
        assert_eq!(theme.selected_bg, fixed.accent, "{}", fixed.name);
        let ratio = contrast_ratio(theme.selected_fg, theme.selected_bg);
        if fixed.name == "Dusk Term" {
            // Decision 1 of 2026-11-27: Dusk Term as given, #131313 on #1D4669.
            assert_eq!(theme.selected_fg, 0x131313);
        } else {
            assert!(ratio >= 4.5, "{}: selected text {ratio:.2}", fixed.name);
        }
        // Text already readable on the accent stays the theme's background.
        if fixed.name != "Dusk Term" && contrast_ratio(fixed.background, fixed.accent) >= 4.5 {
            assert_eq!(theme.selected_fg, fixed.background, "{}", fixed.name);
        }
    }
    // Warm Paper keeps its ten colors; only the derived selected-item text moves.
    let warm = ui_theme("Warm Paper", &[], scheme, true);
    assert_eq!(warm.background, 0xF5F2EB);
    assert_eq!(warm.accent, 0x588157);
    assert_ne!(warm.selected_fg, warm.background);
}
