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
