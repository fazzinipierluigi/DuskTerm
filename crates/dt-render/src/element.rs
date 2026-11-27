//! GPUI element that paints a terminal.

use crate::fonts::FONT_FAMILY;
use crate::metrics::{CellMetrics, TextStyle, grid_size};
use crate::shaping::{Face, GridShaper, PlacedGlyph};
use crate::snapshot::{RowMarks, RowSnapshot, Segment, TextRun as Run};
use dt_core::theme::Theme;
use dt_term::{CursorShape, CursorState, Selection, Terminal};
use gpui::{
    App, Bounds, FontStyle, FontWeight, GlyphId, Hsla, IntoElement, Pixels, RenderOnce, Rgba,
    SharedString, StrikethroughStyle, Styled, TextRun, UnderlineStyle, Window, canvas, fill, font,
    outline, point, px, rgb, size,
};
use std::cell::{Cell as StdCell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Terminal shared between the PTY thread and the UI.
pub type SharedTerminal = Arc<Mutex<Terminal>>;

/// Last painted geometry, used for mouse hit testing.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    /// The grid's area: the pane less the padding on each side.
    pub bounds: Bounds<Pixels>,
    pub metrics: CellMetrics,
    pub cols: u16,
    pub rows: u16,
    /// Space between the pane edges and the grid.
    pub padding: f32,
}

impl Geometry {
    /// The grid that fits in `pane` with `padding` on each side.
    #[must_use]
    pub fn new(pane: Bounds<Pixels>, metrics: CellMetrics, padding: f32) -> Self {
        let padding = if padding.is_finite() {
            padding.max(0.0)
        } else {
            0.0
        };
        let (cols, rows) = grid_size(
            pane.size,
            size(px(metrics.width), px(metrics.height)),
            padding,
        );
        let inset = px(padding);
        let bounds = Bounds::new(
            pane.origin + point(inset, inset),
            size(
                (pane.size.width - inset * 2.0).max(px(0.0)),
                (pane.size.height - inset * 2.0).max(px(0.0)),
            ),
        );
        Self {
            bounds,
            metrics,
            cols,
            rows,
            padding,
        }
    }

    /// The top edge of the pane, above the padding.
    #[must_use]
    pub fn pane_top(&self) -> Pixels {
        self.bounds.origin.y - px(self.padding)
    }

    /// Converts a window position to a clamped view cell; the padding maps to the nearest edge
    /// cell.
    #[must_use]
    pub fn cell_at(&self, position: gpui::Point<Pixels>) -> (u16, u16) {
        let x = f32::from(position.x - self.bounds.origin.x) / self.metrics.width;
        let y = f32::from(position.y - self.bounds.origin.y) / self.metrics.height;
        (
            x.floor().clamp(0.0, f32::from(self.cols.saturating_sub(1))) as u16,
            y.floor().clamp(0.0, f32::from(self.rows.saturating_sub(1))) as u16,
        )
    }
}

/// Paints the visible terminal rows.
#[derive(IntoElement)]
pub struct TerminalElement {
    terminal: SharedTerminal,
    theme: Theme,
    selection: Option<Selection>,
    focused: bool,
    cursor_on: bool,
    text: TextStyle,
    geometry: Rc<StdCell<Option<Geometry>>>,
    on_grid: Rc<dyn Fn(u16, u16)>,
    on_painted: Rc<dyn Fn()>,
    shaper: Rc<RefCell<GridShaper>>,
    highlighter: Option<Highlighter>,
}

/// Colors text by column, such as the highlight module's keyword rules: for a row's text it
/// returns `(first column, end column, foreground, background)` ranges.
pub type Highlighter =
    std::sync::Arc<dyn Fn(&str) -> Vec<(u16, u16, u32, Option<u32>)> + Send + Sync>;

impl TerminalElement {
    /// Recolors matching text on every row this element paints.
    #[must_use]
    pub fn with_highlighter(mut self, highlighter: Option<Highlighter>) -> Self {
        self.highlighter = highlighter;
        self
    }

    #[allow(
        clippy::too_many_arguments,
        reason = "plain view state passed once per frame"
    )]
    #[must_use]
    pub fn new(
        terminal: SharedTerminal,
        theme: Theme,
        selection: Option<Selection>,
        focused: bool,
        cursor_on: bool,
        text: TextStyle,
        geometry: Rc<StdCell<Option<Geometry>>>,
        on_grid: Rc<dyn Fn(u16, u16)>,
        on_painted: Rc<dyn Fn()>,
        shaper: Rc<RefCell<GridShaper>>,
    ) -> Self {
        Self {
            terminal,
            theme,
            selection,
            focused,
            cursor_on,
            text,
            geometry,
            on_grid,
            on_painted,
            shaper,
            highlighter: None,
        }
    }
}

fn color(value: u32) -> Hsla {
    let rgba: Rgba = rgb(value);
    rgba.into()
}

struct Frame {
    rows: Vec<RowSnapshot>,
    cursor: Option<CursorState>,
    background: u32,
}

#[hotpath::measure]
fn capture(element: &TerminalElement, cols: u16, rows: u16) -> Option<Frame> {
    let term = element.terminal.lock().ok()?;
    let (term_cols, term_rows) = term.size();
    let visible_rows = rows.min(term_rows);
    let live = term.scroll_offset() == 0;
    let mut cursor = term.cursor();
    // While a resize settles the grid can be taller than the view: the view shows the rows up
    // to the cursor's, like the bottom-anchored screen the reflow will give.
    let first = if live {
        (cursor.y + 1).saturating_sub(visible_rows)
    } else {
        0
    };
    cursor.y -= first;
    let show_cursor = live
        && cursor.visible
        && cursor.x < cols
        && (element.cursor_on || !cursor.blinking || !element.focused);
    let range = element
        .selection
        .as_ref()
        .filter(|s| !s.is_empty())
        .and_then(|s| term.selection_range(s));
    let reverse = term.modes().reverse_video;
    let mut snapshots = Vec::with_capacity(usize::from(visible_rows));
    for y in first..first + visible_rows {
        let selected = range.and_then(|range| {
            let line = term.point_at(0, y).line;
            if line < range.start.line || line > range.end.line {
                return None;
            }
            let start = if range.block || line == range.start.line {
                range.start.col
            } else {
                0
            };
            let end = if range.block || line == range.end.line {
                range.end.col.saturating_add(1).min(term_cols)
            } else {
                term_cols
            };
            Some((start.min(term_cols), end))
        });
        let block_cursor = (show_cursor
            && element.focused
            && cursor.shape == CursorShape::Block
            && cursor.y + first == y)
            .then_some(cursor.x);
        let marks = RowMarks {
            selected,
            block_cursor,
        };
        let ranges = element
            .highlighter
            .as_ref()
            .map_or_else(Vec::new, |highlight| highlight(&term.display_text(y)));
        let paint = |x: u16| {
            ranges
                .iter()
                .find(|(start, end, _, _)| (*start..*end).contains(&x))
                .map(|(_, _, fg, bg)| (*fg, *bg))
        };
        snapshots.push(term.with_display_row(y, |cells, extra| {
            let width = usize::from(cols.min(term_cols)).min(cells.len());
            RowSnapshot::from_cells_painted(
                &cells[..width],
                extra,
                &element.theme,
                marks,
                reverse,
                element.text.minimum_contrast,
                &paint,
            )
        }));
    }
    let background = if reverse {
        element.theme.terminal_foreground
    } else {
        element.theme.terminal_background
    };
    Some(Frame {
        rows: snapshots,
        cursor: show_cursor.then_some(cursor),
        background,
    })
}

fn text_runs(runs: &[Run], style: &TextStyle) -> Vec<TextRun> {
    runs.iter()
        .map(|run| {
            let mut face = crate::fonts::terminal_font();
            face.weight = FontWeight(f32::from(style.weight_of(run.bold)));
            if run.italic {
                face.style = FontStyle::Italic;
            }
            let fg = color(run.fg);
            TextRun {
                len: run.len,
                font: face,
                color: fg,
                background_color: None,
                underline: run.underline.then_some(UnderlineStyle {
                    thickness: px(1.0),
                    color: Some(fg),
                    wavy: false,
                }),
                strikethrough: run.strike.then_some(StrikethroughStyle {
                    thickness: px(1.0),
                    color: Some(fg),
                }),
            }
        })
        .collect()
}

fn face_font(face: Face) -> gpui::Font {
    let mut base = font(FONT_FAMILY);
    if matches!(face, Face::Bold | Face::BoldItalic) {
        base.weight = FontWeight::BOLD;
    }
    if matches!(face, Face::Italic | Face::BoldItalic) {
        base.style = FontStyle::Italic;
    }
    base
}

fn paint_glyphs(
    segment: &Segment,
    glyphs: &[PlacedGlyph],
    face: Face,
    at: gpui::Point<Pixels>,
    metrics: CellMetrics,
    window: &mut Window,
) {
    let system = window.text_system();
    let id = system.resolve_font(&face_font(face));
    let size_px = px(metrics.font_size);
    let ascent = f32::from(system.ascent(id, size_px));
    let descent = f32::from(system.descent(id, size_px)).abs();
    let baseline = f32::from(at.y) + (metrics.height - ascent - descent) / 2.0 + ascent;
    let (mut run, mut run_end) = (0, segment.runs[0].len);
    for glyph in glyphs {
        let byte = glyph.byte as usize;
        while byte >= run_end && run + 1 < segment.runs.len() {
            run += 1;
            run_end += segment.runs[run].len;
        }
        if segment.text.as_bytes().get(byte) == Some(&b' ') {
            continue;
        }
        let x = f32::from(at.x) + f32::from(glyph.cell) * metrics.width + glyph.x;
        let origin = point(px(x), px(baseline - glyph.y));
        if let Err(error) = window.paint_glyph(
            origin,
            id,
            GlyphId(u32::from(glyph.id)),
            size_px,
            color(segment.runs[run].fg),
        ) {
            tracing::warn!(%error, "failed to paint glyph");
        }
    }
    let (mut start, mut cell) = (0, 0.0);
    for run in &segment.runs {
        let cells = segment.text[start..start + run.len].chars().count() as f32;
        let left = f32::from(at.x) + cell * metrics.width;
        let width = cells * metrics.width;
        if run.underline {
            let area = Bounds::new(
                point(px(left), px(baseline + 2.0)),
                size(px(width), px(1.0)),
            );
            window.paint_quad(fill(area, color(run.fg)));
        }
        if run.strike {
            let area = Bounds::new(
                point(px(left), px(baseline - ascent * 0.32)),
                size(px(width), px(1.0)),
            );
            window.paint_quad(fill(area, color(run.fg)));
        }
        start += run.len;
        cell += cells;
    }
}

fn paint_segment(
    segment: &Segment,
    at: gpui::Point<Pixels>,
    metrics: CellMetrics,
    style: &TextStyle,
    shaper: &mut GridShaper,
    window: &mut Window,
    cx: &mut App,
) {
    let Some(first) = segment.runs.first() else {
        return;
    };
    let face = style.face(first.bold, first.italic);
    if let Some(glyphs) = shaper.shape(face, &segment.text, metrics.font_size) {
        paint_glyphs(segment, &glyphs, face, at, metrics, window);
        return;
    }
    // Characters outside the embedded font use the system font fallback.
    let runs = text_runs(&segment.runs, style);
    let shaped = window.text_system().shape_line(
        SharedString::from(segment.text.clone()),
        px(metrics.font_size),
        &runs,
        Some(px(metrics.width)),
    );
    if let Err(error) = shaped.paint(at, px(metrics.height), window, cx) {
        tracing::warn!(%error, "failed to paint terminal text");
    }
}

fn paint_cursor(
    frame: &Frame,
    element: &TerminalElement,
    bounds: Bounds<Pixels>,
    m: CellMetrics,
    window: &mut Window,
) {
    let Some(cursor) = frame.cursor else { return };
    let origin = bounds.origin
        + point(
            px(f32::from(cursor.x) * m.width),
            px(f32::from(cursor.y) * m.height),
        );
    let accent = color(element.theme.cursor);
    if !element.focused {
        let area = Bounds::new(origin, size(px(m.width), px(m.height)));
        window.paint_quad(outline(area, accent, gpui::BorderStyle::Solid));
        return;
    }
    let area = match cursor.shape {
        CursorShape::Block => return,
        CursorShape::Bar => Bounds::new(origin, size(px(2.0), px(m.height))),
        CursorShape::Underline => Bounds::new(
            origin + point(px(0.0), px(m.height - 2.0)),
            size(px(m.width), px(2.0)),
        ),
    };
    window.paint_quad(fill(area, accent));
}

#[hotpath::measure]
fn paint(element: &TerminalElement, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let metrics = CellMetrics::measure(window, element.text);
    let geometry = Geometry::new(bounds, metrics, element.text.padding);
    let (cols, rows) = (geometry.cols, geometry.rows);
    element.geometry.set(Some(geometry));
    (element.on_grid)(cols, rows);
    (element.on_painted)();
    let Some(frame) = capture(element, cols, rows) else {
        return;
    };
    window.paint_quad(fill(
        bounds,
        color(frame.background).opacity(f32::from(element.theme.alpha) / 255.0),
    ));
    // The background fills the whole pane; rows, selection and cursor start inside the padding.
    let grid = geometry.bounds;
    for (y, row) in frame.rows.iter().enumerate() {
        let top = y as f32 * metrics.height;
        for run in &row.backgrounds {
            let at = grid.origin + point(px(f32::from(run.col) * metrics.width), px(top));
            let area = size(px(f32::from(run.cols) * metrics.width), px(metrics.height));
            window.paint_quad(fill(Bounds::new(at, area), color(run.color)));
        }
    }
    let shaper_cell = element.shaper.clone();
    let mut shaper = shaper_cell.borrow_mut();
    for (y, row) in frame.rows.iter().enumerate() {
        let top = y as f32 * metrics.height;
        for segment in &row.segments {
            let at = grid.origin + point(px(f32::from(segment.col) * metrics.width), px(top));
            paint_segment(segment, at, metrics, &element.text, &mut shaper, window, cx);
        }
    }
    paint_cursor(&frame, element, grid, metrics, window);
}

impl RenderOnce for TerminalElement {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| paint(&self, bounds, window, cx),
        )
        .size_full()
    }
}
