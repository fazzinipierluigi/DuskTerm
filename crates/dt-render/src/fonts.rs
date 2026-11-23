//! Embedded fonts. They stay in the binary and are paged in only when used.

use gpui::App;
use std::borrow::Cow;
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
