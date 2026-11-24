//! Default palette.
#![allow(clippy::unreadable_literal)]

use dt_core::theme::{Theme, contrast_ratio};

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
