//! Cell measurement.

use crate::fonts::FONT_FAMILY;
use gpui::{Window, font, px};

const LINE_HEIGHT_FACTOR: f32 = 1.2;

/// Cell size in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct CellMetrics {
    pub width: f32,
    pub height: f32,
    pub font_size: f32,
}

impl CellMetrics {
    /// Measures the embedded font.
    #[must_use]
    pub fn measure(window: &Window, font_size: f32) -> Self {
        let system = window.text_system();
        let id = system.resolve_font(&font(FONT_FAMILY));
        let size = px(font_size);
        let width = system
            .advance(id, size, 'M')
            .map_or(font_size * 0.6, |advance| f32::from(advance.width));
        let glyph_height =
            f32::from(system.ascent(id, size)) + f32::from(system.descent(id, size)).abs();
        let height = (glyph_height.max(font_size) * LINE_HEIGHT_FACTOR).ceil();
        Self {
            width,
            height,
            font_size,
        }
    }
}

fn cells(available: f32, cell: f32) -> u16 {
    if !available.is_finite() || !cell.is_finite() || cell <= 0.0 {
        return 1;
    }
    (available / cell).floor().clamp(1.0, f32::from(u16::MAX)) as u16
}

/// Columns and rows that fit, never less than one.
#[must_use]
pub fn grid_size(width: f32, height: f32, metrics: &CellMetrics) -> (u16, u16) {
    (cells(width, metrics.width), cells(height, metrics.height))
}
