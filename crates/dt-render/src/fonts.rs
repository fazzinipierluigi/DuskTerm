//! Embedded fonts. They stay in the binary and are paged in only when used.

use gpui::{App, FontFallbacks, SharedString};
use std::borrow::Cow;
use std::sync::RwLock;
use thiserror::Error;

/// Family name of the embedded font.
pub const FONT_FAMILY: &str = "JetBrainsMono Nerd Font Mono";

/// Embedded faces: Regular, Bold, Italic, Bold Italic.
pub(crate) static FONT_DATA: [&[u8]; 4] = [
    include_bytes!("../../../assets/fonts/Regular.ttf"),
    include_bytes!("../../../assets/fonts/Bold.ttf"),
    include_bytes!("../../../assets/fonts/Italic.ttf"),
    include_bytes!("../../../assets/fonts/BoldItalic.ttf"),
];

/// Rendering setup failure.
#[derive(Debug, Error)]
pub enum RenderError {
    #[error("failed to load embedded fonts: {0}")]
    Fonts(String),
}

/// Registers the embedded fonts with GPUI.
///
/// # Errors
/// Returns [`RenderError::Fonts`] if the font data is rejected.
pub fn register_fonts(cx: &App) -> Result<(), RenderError> {
    cx.text_system()
        .add_fonts(FONT_DATA.iter().map(|font| Cow::Borrowed(*font)).collect())
        .map_err(|error| RenderError::Fonts(error.to_string()))
}

/// The terminal font chosen in settings. `None` is the embedded font.
struct TerminalFont {
    family: Option<SharedString>,
    fallbacks: Option<FontFallbacks>,
}

static TERMINAL_FONT: RwLock<TerminalFont> = RwLock::new(TerminalFont {
    family: None,
    fallbacks: None,
});

/// Sets the terminal font family and Tabby's fallback font. Families other than the embedded
/// one are shaped by GPUI's text system, which also loads them.
pub fn set_terminal_font(family: Option<&str>, fallback: Option<&str>) {
    let family = family
        .map(str::trim)
        .filter(|name| !name.is_empty() && *name != FONT_FAMILY)
        .map(|name| SharedString::from(name.to_owned()));
    let fallbacks = fallback
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(|name| FontFallbacks::from_fonts(vec![name.to_owned()]));
    let mut current = TERMINAL_FONT
        .write()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    *current = TerminalFont { family, fallbacks };
}

/// Whether the terminal draws with the embedded font and its own shaper.
pub(crate) fn uses_embedded() -> bool {
    TERMINAL_FONT
        .read()
        .map_or(true, |current| current.family.is_none())
}

/// The terminal font with its fallbacks, for GPUI's text system.
pub(crate) fn terminal_font() -> gpui::Font {
    let current = TERMINAL_FONT
        .read()
        .unwrap_or_else(std::sync::PoisonError::into_inner);
    let mut base = gpui::font(
        current
            .family
            .clone()
            .unwrap_or_else(|| SharedString::new_static(FONT_FAMILY)),
    );
    base.fallbacks.clone_from(&current.fallbacks);
    base
}

/// Registers font files read from disk, such as a downloaded Nerd Font family.
///
/// # Errors
/// Returns [`RenderError::Fonts`] if GPUI rejects the data.
pub fn register_font_data(cx: &App, fonts: Vec<Vec<u8>>) -> Result<(), RenderError> {
    cx.text_system()
        .add_fonts(fonts.into_iter().map(Cow::Owned).collect())
        .map_err(|error| RenderError::Fonts(error.to_string()))
}
