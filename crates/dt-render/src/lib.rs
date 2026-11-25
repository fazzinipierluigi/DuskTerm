//! Terminal rendering on `GPUI`, with embedded `JetBrains Mono` Nerd Font.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_precision_loss,
    clippy::cast_sign_loss,
    clippy::similar_names,
    clippy::struct_excessive_bools,
    reason = "grid and pixel values are clamped before conversion"
)]

mod element;
mod fonts;
mod metrics;
mod shaping;
mod snapshot;

pub use element::{Geometry, Highlighter, SharedTerminal, TerminalElement};
pub use fonts::{FONT_FAMILY, RenderError, register_font_data, register_fonts, set_terminal_font};
pub use metrics::{CellMetrics, TextStyle, cell_height, grid_size};
pub use shaping::{Face, GridShaper, PlacedGlyph};
pub use snapshot::{BackgroundRun, RowMarks, RowSnapshot, Segment, TextRun};
