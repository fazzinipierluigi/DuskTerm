//! Converts terminal cells into text segments and background runs.

use dt_core::theme::Theme;
use dt_term::{BOLD, Cell, DEFAULT_COLOR, DIM, HIDDEN, INVERSE, ITALIC, STRIKE, UNDERLINE};

const INDEXED_MASK: u32 = 0xff00_0000;
const INDEXED_TAG: u32 = 0x0100_0000;

/// A styled byte range of a segment.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct TextRun {
    pub len: usize,
    pub fg: u32,
    pub bold: bool,
    pub italic: bool,
    pub underline: bool,
    pub strike: bool,
}

/// Text painted from one column. Wide and combining cells get their own segment.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct Segment {
    pub col: u16,
    pub text: String,
    pub runs: Vec<TextRun>,
}

/// A horizontal background span.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct BackgroundRun {
    pub col: u16,
    pub cols: u16,
    pub color: u32,
}

/// Per-row overlays.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct RowMarks {
    /// Selected columns as `[start, end)`.
    pub selected: Option<(u16, u16)>,
    pub block_cursor: Option<u16>,
}

/// One row, ready to shape and paint.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct RowSnapshot {
    pub segments: Vec<Segment>,
    pub backgrounds: Vec<BackgroundRun>,
}

fn resolve(color: u32, default: u32, theme: &Theme) -> u32 {
    if color == DEFAULT_COLOR {
        default
    } else if color & INDEXED_MASK == INDEXED_TAG {
        theme.indexed(color as u8)
    } else {
        color
    }
}

fn blend_half(fg: u32, bg: u32) -> u32 {
    let channel = |shift: u32| u32::midpoint((fg >> shift) & 0xff, (bg >> shift) & 0xff) << shift;
    channel(16) | channel(8) | channel(0)
}

/// Final colors of a cell. A `None` background means the terminal background.
fn cell_colors(
    cell: &Cell,
    x: u16,
    theme: &Theme,
    marks: RowMarks,
    reverse: bool,
) -> (u32, Option<u32>) {
    let flags = cell.style_flags();
    let (default_fg, default_bg) = if reverse {
        (theme.terminal_background, theme.terminal_foreground)
    } else {
        (theme.terminal_foreground, theme.terminal_background)
    };
    let bright = flags & BOLD != 0
        && theme.bold_is_bright
        && cell.fg & INDEXED_MASK == INDEXED_TAG
        && (cell.fg & 0xff) < 8;
    let mut fg = resolve(
        if bright { cell.fg + 8 } else { cell.fg },
        default_fg,
        theme,
    );
    let mut bg = resolve(cell.bg, default_bg, theme);
    if flags & INVERSE != 0 {
        std::mem::swap(&mut fg, &mut bg);
    }
    if flags & DIM != 0 {
        fg = blend_half(fg, bg);
    }
    if flags & HIDDEN != 0 {
        fg = bg;
    }
    let spacer_of_cursor = cell.is_spacer() && marks.block_cursor == x.checked_sub(1);
    if marks.block_cursor == Some(x) || spacer_of_cursor {
        return (theme.cursor_text, Some(theme.cursor));
    }
    if marks
        .selected
        .is_some_and(|(start, end)| (start..end).contains(&x))
    {
        return (theme.selection_fg, Some(theme.selection_bg));
    }
    (fg, (bg != theme.terminal_background).then_some(bg))
}

/// Powerline separators (U+E0A0-E0D7) and box drawing and block elements (U+2500-259F) join
/// with a neighbouring cell's background, so they keep their color under the minimum contrast,
/// as xterm.js does in Tabby.
fn keeps_color_under_contrast(ch: char) -> bool {
    matches!(ch, '\u{e0a0}'..='\u{e0d7}' | '\u{2500}'..='\u{259f}')
}

fn push_text(segment: &mut Segment, text: &str, run: TextRun) {
    segment.text.push_str(text);
    match segment.runs.last_mut() {
        Some(last)
            if TextRun {
                len: last.len,
                ..run
            } == *last =>
        {
            last.len += text.len();
        }
        _ => segment.runs.push(TextRun {
            len: text.len(),
            ..run
        }),
    }
}

impl RowSnapshot {
    /// Builds a snapshot. `extra` returns the combining marks of a column.
    #[must_use]
    pub fn from_cells<'a>(
        cells: &'a [Cell],
        extra: &dyn Fn(usize) -> Option<&'a str>,
        theme: &Theme,
        marks: RowMarks,
        reverse_video: bool,
        contrast: f32,
    ) -> Self {
        Self::from_cells_painted(cells, extra, theme, marks, reverse_video, contrast, &|_| {
            None
        })
    }

    /// As [`RowSnapshot::from_cells`], with `paint` overriding the foreground and background of
    /// a column, as highlight rules do. The cursor and the selection keep their colors.
    #[must_use]
    pub fn from_cells_painted<'a>(
        cells: &'a [Cell],
        extra: &dyn Fn(usize) -> Option<&'a str>,
        theme: &Theme,
        marks: RowMarks,
        reverse_video: bool,
        contrast: f32,
        paint: &dyn Fn(u16) -> Option<(u32, Option<u32>)>,
    ) -> Self {
        let mut row = Self::default();
        // Most cells share colors: remember the last adjusted pair.
        let mut memo: Option<(u32, u32, u32)> = None;
        let last_text = cells
            .iter()
            .rposition(|cell| cell.ch != ' ' || cell.is_wide())
            .map_or(0, |index| index + 1);
        let mut current: Option<Segment> = None;
        let mut buffer = [0; 4];
        for (index, cell) in cells.iter().enumerate() {
            let x = index as u16;
            let (mut fg, mut bg) = cell_colors(cell, x, theme, marks, reverse_video);
            let adjustable = marks.block_cursor != Some(x)
                && !marks
                    .selected
                    .is_some_and(|(start, end)| (start..end).contains(&x));
            if adjustable && let Some((paint_fg, paint_bg)) = paint(x) {
                fg = paint_fg;
                if paint_bg.is_some() {
                    bg = paint_bg;
                }
            }
            let painted_bg = bg.unwrap_or(theme.terminal_background);
            if contrast > 1.0 && adjustable && !keeps_color_under_contrast(cell.ch) {
                fg = match memo {
                    Some((from, under, to)) if from == fg && under == painted_bg => to,
                    _ => {
                        let to = dt_core::theme::ensure_contrast(fg, painted_bg, contrast);
                        memo = Some((fg, painted_bg, to));
                        to
                    }
                };
            }
            if let Some(color) = bg {
                match row.backgrounds.last_mut() {
                    Some(last) if last.color == color && last.col + last.cols == x => {
                        last.cols += 1;
                    }
                    _ => row.backgrounds.push(BackgroundRun {
                        col: x,
                        cols: 1,
                        color,
                    }),
                }
            }
            if cell.is_spacer() || index >= last_text {
                continue;
            }
            let flags = cell.style_flags();
            let run = TextRun {
                len: 0,
                fg,
                bold: flags & BOLD != 0,
                italic: flags & ITALIC != 0,
                underline: flags & UNDERLINE != 0,
                strike: flags & STRIKE != 0,
            };
            if cell.is_wide() || cell.has_combining() {
                row.segments.extend(current.take());
                let mut text = cell.ch.to_string();
                if let Some(marks_text) = extra(index) {
                    text.push_str(marks_text);
                }
                let mut alone = Segment {
                    col: x,
                    ..Segment::default()
                };
                push_text(&mut alone, &text, run);
                row.segments.push(alone);
                continue;
            }
            // GPUI shapes a line with one font, so every font change needs its own segment.
            if current
                .as_ref()
                .and_then(|segment| segment.runs.last())
                .is_some_and(|last| (last.bold, last.italic) != (run.bold, run.italic))
            {
                row.segments.extend(current.take());
            }
            let segment = current.get_or_insert_with(|| Segment {
                col: x,
                ..Segment::default()
            });
            push_text(segment, cell.ch.encode_utf8(&mut buffer), run);
        }
        row.segments.extend(current);
        row
    }
}
