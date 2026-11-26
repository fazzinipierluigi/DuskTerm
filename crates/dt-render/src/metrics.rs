//! Cell measurement.

use gpui::{Pixels, Size, Window, px};

/// Cell height as xterm.js computes it in Tabby: the font's ascent plus descent, rounded up,
/// times Tabby's line height of max(1, (size + 2 × padding) / size), rounded down.
#[must_use]
pub fn cell_height(ascent: f32, descent: f32, font_size: f32, line_padding: f32) -> f32 {
    let char_height = (ascent + descent.abs()).ceil();
    let line_height = if font_size > 0.0 {
        ((font_size + 2.0 * line_padding) / font_size).max(1.0)
    } else {
        1.0
    };
    (char_height * line_height).floor().max(1.0)
}

/// Text settings that decide the cell size.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct TextStyle {
    pub font_size: f32,
    /// Extra space above and below each line, in pixels, as Tabby's `terminal.linePadding`.
    pub line_padding: f32,
    /// Space between the grid and each edge of the pane, in pixels.
    pub padding: f32,
    /// Tabby's minimum contrast ratio for text; 1 keeps colors as they are.
    pub minimum_contrast: f32,
    /// CSS-style weights of normal and bold text.
    pub weight: u16,
    pub bold_weight: u16,
}

impl TextStyle {
    /// The weight a run is drawn with.
    #[must_use]
    pub const fn weight_of(&self, bold: bool) -> u16 {
        if bold { self.bold_weight } else { self.weight }
    }

    /// The embedded face nearest to the run's weight, as CSS font matching picks between faces of
    /// 400 and 700: weights above 500 take the bold face.
    #[must_use]
    pub const fn face(&self, bold: bool, italic: bool) -> crate::shaping::Face {
        crate::shaping::Face::from_style(self.weight_of(bold) > 500, italic)
    }
}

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
    pub fn measure(window: &Window, style: TextStyle) -> Self {
        let system = window.text_system();
        let id = system.resolve_font(&crate::fonts::terminal_font());
        let font_size = style.font_size;
        let size = px(font_size);
        let width = system
            .advance(id, size, 'M')
            .map_or(font_size * 0.6, |advance| f32::from(advance.width));
        let height = cell_height(
            f32::from(system.ascent(id, size)),
            f32::from(system.descent(id, size)),
            font_size,
            style.line_padding,
        );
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

/// Columns and rows that fit in `pane` once `padding` is taken from each side, never less than
/// one.
#[must_use]
pub fn grid_size(pane: Size<Pixels>, cell: Size<Pixels>, padding: f32) -> (u16, u16) {
    let inset = 2.0 * padding.max(0.0);
    (
        cells(f32::from(pane.width) - inset, f32::from(cell.width)),
        cells(f32::from(pane.height) - inset, f32::from(cell.height)),
    )
}
