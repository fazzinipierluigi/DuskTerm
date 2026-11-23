//! GPUI element that paints a terminal.

use crate::fonts::FONT_FAMILY;
use crate::metrics::{CellMetrics, grid_size};
use crate::snapshot::{RowMarks, RowSnapshot, TextRun as Run};
use dt_core::theme::Theme;
use dt_term::{CursorShape, CursorState, Selection, Terminal};
use gpui::{
    App, Bounds, FontStyle, FontWeight, Hsla, IntoElement, Pixels, RenderOnce, Rgba, SharedString,
    StrikethroughStyle, Styled, TextRun, UnderlineStyle, Window, canvas, fill, font, outline,
    point, px, rgb, size,
};
use std::cell::Cell as StdCell;
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Terminal shared between the PTY thread and the UI.
pub type SharedTerminal = Arc<Mutex<Terminal>>;

/// Last painted geometry, used for mouse hit testing.
#[derive(Clone, Copy, Debug)]
pub struct Geometry {
    pub bounds: Bounds<Pixels>,
    pub metrics: CellMetrics,
    pub cols: u16,
    pub rows: u16,
}

impl Geometry {
    /// Converts a window position to a clamped view cell.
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
    font_size: f32,
    geometry: Rc<StdCell<Option<Geometry>>>,
    on_grid: Rc<dyn Fn(u16, u16)>,
    on_painted: Rc<dyn Fn()>,
}

impl TerminalElement {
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
        font_size: f32,
        geometry: Rc<StdCell<Option<Geometry>>>,
        on_grid: Rc<dyn Fn(u16, u16)>,
        on_painted: Rc<dyn Fn()>,
    ) -> Self {
        Self {
            terminal,
            theme,
            selection,
            focused,
            cursor_on,
            font_size,
            geometry,
            on_grid,
            on_painted,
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

fn capture(element: &TerminalElement, cols: u16, rows: u16) -> Option<Frame> {
    let term = element.terminal.lock().ok()?;
    let (term_cols, term_rows) = term.size();
    let visible_rows = rows.min(term_rows);
    let live = term.scroll_offset() == 0;
    let cursor = term.cursor();
    let show_cursor =
        live && cursor.visible && (element.cursor_on || !cursor.blinking || !element.focused);
    let range = element
        .selection
        .as_ref()
        .filter(|s| !s.is_empty())
        .and_then(|s| term.selection_range(s));
    let reverse = term.modes().reverse_video;
    let mut snapshots = Vec::with_capacity(usize::from(visible_rows));
    for y in 0..visible_rows {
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
        let block_cursor =
            (show_cursor && element.focused && cursor.shape == CursorShape::Block && cursor.y == y)
                .then_some(cursor.x);
        let marks = RowMarks {
            selected,
            block_cursor,
        };
        snapshots.push(term.with_display_row(y, |cells, extra| {
            let width = usize::from(cols.min(term_cols)).min(cells.len());
            RowSnapshot::from_cells(&cells[..width], extra, &element.theme, marks, reverse)
        }));
    }
    let background = if reverse {
        element.theme.foreground
    } else {
        element.theme.background
    };
    Some(Frame {
        rows: snapshots,
        cursor: show_cursor.then_some(cursor),
        background,
    })
}

fn text_runs(runs: &[Run]) -> Vec<TextRun> {
    runs.iter()
        .map(|run| {
            let mut face = font(FONT_FAMILY);
            if run.bold {
                face.weight = FontWeight::BOLD;
            }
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

fn paint(element: &TerminalElement, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut App) {
    let metrics = CellMetrics::measure(window, element.font_size);
    let (cols, rows) = grid_size(
        f32::from(bounds.size.width),
        f32::from(bounds.size.height),
        &metrics,
    );
    element.geometry.set(Some(Geometry {
        bounds,
        metrics,
        cols,
        rows,
    }));
    (element.on_grid)(cols, rows);
    (element.on_painted)();
    let Some(frame) = capture(element, cols, rows) else {
        return;
    };
    window.paint_quad(fill(bounds, color(frame.background)));
    for (y, row) in frame.rows.iter().enumerate() {
        let top = y as f32 * metrics.height;
        for run in &row.backgrounds {
            let at = bounds.origin + point(px(f32::from(run.col) * metrics.width), px(top));
            let area = size(px(f32::from(run.cols) * metrics.width), px(metrics.height));
            window.paint_quad(fill(Bounds::new(at, area), color(run.color)));
        }
    }
    for (y, row) in frame.rows.iter().enumerate() {
        let top = y as f32 * metrics.height;
        for segment in &row.segments {
            let runs = text_runs(&segment.runs);
            let shaped = window.text_system().shape_line(
                SharedString::from(segment.text.clone()),
                px(metrics.font_size),
                &runs,
                Some(px(metrics.width)),
            );
            let at = bounds.origin + point(px(f32::from(segment.col) * metrics.width), px(top));
            if let Err(error) = shaped.paint(at, px(metrics.height), window, cx) {
                tracing::warn!(%error, "failed to paint terminal text");
            }
        }
    }
    paint_cursor(&frame, element, bounds, metrics, window);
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
