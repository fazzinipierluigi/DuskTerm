//! Conversion of terminal rows into paintable runs.
#![allow(
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::cast_possible_truncation
)]

use dt_core::theme::Theme;
use dt_render::{CellMetrics, Geometry, RowMarks, RowSnapshot, grid_size};
use dt_term::{Terminal, TerminalConfig};
use gpui::{Bounds, point, px, size};

fn snapshot(text: &str, marks: RowMarks) -> RowSnapshot {
    let mut t = Terminal::new(TerminalConfig {
        cols: 20,
        rows: 2,
        scrollback: 0,
    });
    t.feed(text.as_bytes());
    RowSnapshot::from_cells(
        t.row(0),
        &|x| t.combining(x as u16, 0),
        &Theme::dusk(),
        marks,
        false,
        1.0,
    )
}

fn snapshot_with_contrast(text: &str, ratio: f32) -> RowSnapshot {
    let mut t = Terminal::new(TerminalConfig {
        cols: 20,
        rows: 2,
        scrollback: 0,
    });
    t.feed(text.as_bytes());
    RowSnapshot::from_cells(
        t.row(0),
        &|x| t.combining(x as u16, 0),
        &Theme::dusk(),
        RowMarks::default(),
        false,
        ratio,
    )
}

#[test]
fn minimum_contrast_lifts_dark_text() {
    let theme = Theme::dusk();
    // Black on the default background is nearly invisible: Tabby's ratio of 4 lifts it.
    let plain = snapshot_with_contrast("\x1b[38;2;20;20;20mab", 1.0);
    assert_eq!(plain.segments[0].runs[0].fg, 0x14_1414);
    let lifted = snapshot_with_contrast("\x1b[38;2;20;20;20mab", 4.0);
    let fg = lifted.segments[0].runs[0].fg;
    assert!(
        dt_core::theme::contrast_ratio(fg, theme.terminal_background) >= 4.0,
        "{fg:06x}"
    );
}

/// Powerline separators and box drawing share their color with a neighbouring background, as
/// xterm.js in Tabby: the minimum contrast must not lift them, or a separator in the segment's
/// color (powerlevel10k's 236) turns into a lighter arrow beside the segment.
#[test]
fn minimum_contrast_keeps_powerline_and_box_drawing_colors() {
    let segment_bg = Theme::dusk().indexed(236);
    for glyph in ['\u{e0b0}', '\u{e0b2}', '\u{e0b4}', '\u{e0b6}', '─', '█'] {
        let row = snapshot_with_contrast(&format!("\x1b[38;5;236m{glyph}"), 4.0);
        assert_eq!(
            row.segments[0].runs[0].fg, segment_bg,
            "U+{:04X}",
            glyph as u32
        );
    }
    // Text in the same color is still lifted.
    let text = snapshot_with_contrast("\x1b[38;5;236mab", 4.0);
    assert_ne!(text.segments[0].runs[0].fg, segment_bg);
}

#[test]
fn runs_merge_equal_styles() {
    let row = snapshot("abc\x1b[31mde\x1b[31mf\x1b[0mg", RowMarks::default());
    assert_eq!(row.segments.len(), 1);
    assert_eq!(row.segments[0].text, "abcdefg");
    let lengths: Vec<_> = row.segments[0].runs.iter().map(|run| run.len).collect();
    assert_eq!(lengths, [3, 3, 1]);
    assert_eq!(row.segments[0].runs[1].fg, Theme::dusk().ansi[1]);
}

#[test]
fn run_lengths_are_utf8_bytes() {
    let row = snapshot("é\x1b[31m→x", RowMarks::default());
    let segment = &row.segments[0];
    assert_eq!(segment.text, "é→x");
    assert_eq!(
        segment.runs.iter().map(|run| run.len).sum::<usize>(),
        segment.text.len()
    );
    assert_eq!(segment.runs[0].len, 2);
}

#[test]
fn wide_spacers_emit_no_text() {
    let row = snapshot("a界b", RowMarks::default());
    let parts: Vec<_> = row
        .segments
        .iter()
        .map(|s| (s.col, s.text.as_str()))
        .collect();
    assert_eq!(parts, [(0, "a"), (1, "界"), (3, "b")]);
}

#[test]
fn combining_mark_keeps_its_cell() {
    let row = snapshot("ae\u{301}b", RowMarks::default());
    let parts: Vec<_> = row
        .segments
        .iter()
        .map(|s| (s.col, s.text.as_str()))
        .collect();
    assert_eq!(parts, [(0, "a"), (1, "e\u{301}"), (2, "b")]);
}

#[test]
fn inverse_and_selection_colors() {
    let theme = Theme::dusk();
    let inverse = snapshot("\x1b[7mx", RowMarks::default());
    assert_eq!(inverse.segments[0].runs[0].fg, theme.terminal_background);
    assert_eq!(inverse.backgrounds[0].color, theme.terminal_foreground);
    let selected = snapshot(
        "abcd",
        RowMarks {
            selected: Some((1, 3)),
            block_cursor: None,
        },
    );
    assert_eq!(selected.backgrounds.len(), 1);
    assert_eq!(
        (selected.backgrounds[0].col, selected.backgrounds[0].cols),
        (1, 2)
    );
    assert_eq!(selected.backgrounds[0].color, theme.selection_bg);
    assert_eq!(selected.segments[0].runs[1].fg, theme.selection_fg);
    let cursor = snapshot(
        "abcd",
        RowMarks {
            selected: None,
            block_cursor: Some(2),
        },
    );
    assert_eq!(cursor.backgrounds[0].color, theme.cursor);
    assert_eq!(cursor.segments[0].runs[1].fg, theme.cursor_text);
}

#[test]
fn grid_size_never_zero() {
    let metrics = CellMetrics {
        width: 10.0,
        height: 20.0,
        font_size: 16.0,
    };
    let cell = size(px(metrics.width), px(metrics.height));
    assert_eq!(grid_size(size(px(805.0), px(410.0)), cell, 0.0), (80, 20));
    assert_eq!(grid_size(size(px(0.0), px(0.0)), cell, 0.0), (1, 1));
    assert_eq!(grid_size(size(px(-5.0), px(f32::NAN)), cell, 0.0), (1, 1));
    // Padding wider than the pane still leaves one cell.
    assert_eq!(grid_size(size(px(10.0), px(10.0)), cell, 30.0), (1, 1));
}

#[test]
fn padding_shrinks_the_grid() {
    let cell = size(px(10.0), px(20.0));
    assert_eq!(grid_size(size(px(800.0), px(600.0)), cell, 8.0), (78, 29));
    assert_eq!(grid_size(size(px(800.0), px(600.0)), cell, 0.0), (80, 30));
}

#[test]
fn mouse_maps_inside_padding() {
    let metrics = CellMetrics {
        width: 10.0,
        height: 20.0,
        font_size: 16.0,
    };
    let pane = Bounds::new(point(px(100.0), px(50.0)), size(px(800.0), px(600.0)));
    let geometry = Geometry::new(pane, metrics, 8.0);
    assert_eq!((geometry.cols, geometry.rows), (78, 29));
    // The grid starts `padding` pixels inside the pane.
    assert_eq!(geometry.bounds.origin, point(px(108.0), px(58.0)));
    assert_eq!(
        geometry.cell_at(point(px(100.0 + 8.0 + 15.0), px(50.0 + 8.0 + 1.0))),
        (1, 0)
    );
    // Inside the padding: column and row 0, never negative.
    assert_eq!(geometry.cell_at(point(px(102.0), px(51.0))), (0, 0));
    // Inside the far padding: the last cell.
    assert_eq!(geometry.cell_at(point(px(898.0), px(648.0))), (77, 28));
}

#[test]
fn ligature_runs_are_not_split_inside_same_style() {
    let row = snapshot("a -> b != c", RowMarks::default());
    assert_eq!(row.segments.len(), 1);
    assert_eq!(row.segments[0].text, "a -> b != c");
    assert_eq!(row.segments[0].runs.len(), 1);
}

#[test]
fn font_change_starts_new_segment() {
    let row = snapshot(
        "\x1b[1mbold\x1b[0m \x1b[3mitalic\x1b[0m x",
        RowMarks::default(),
    );
    let parts: Vec<_> = row
        .segments
        .iter()
        .map(|s| (s.col, s.text.as_str()))
        .collect();
    assert_eq!(parts, [(0, "bold"), (4, " "), (5, "italic"), (11, " x")]);
    assert!(row.segments.iter().all(|segment| {
        segment
            .runs
            .windows(2)
            .all(|pair| (pair[0].bold, pair[0].italic) == (pair[1].bold, pair[1].italic))
    }));
}

#[test]
fn weights_pick_the_nearest_embedded_face() {
    use dt_render::{Face, TextStyle};
    let style = |weight, bold_weight| TextStyle {
        font_size: 14.0,
        line_padding: 0.0,
        padding: 0.0,
        minimum_contrast: 1.0,
        weight,
        bold_weight,
    };
    // Tabby's defaults: 400 and 700.
    assert_eq!(style(400, 700).face(false, false), Face::Regular);
    assert_eq!(style(400, 700).face(true, true), Face::BoldItalic);
    // CSS matching against faces of 400 and 700: above 500 takes the bold face.
    assert_eq!(style(600, 700).face(false, false), Face::Bold);
    assert_eq!(style(400, 500).face(true, false), Face::Regular);
    assert_eq!(style(100, 900).face(false, true), Face::Italic);
}

#[test]
fn bold_text_uses_bright_colors_when_enabled() {
    let row = |bright: bool| {
        let mut t = Terminal::new(TerminalConfig {
            cols: 20,
            rows: 2,
            scrollback: 0,
        });
        t.feed(b"\x1b[1;31mab");
        let theme = Theme {
            bold_is_bright: bright,
            ..Theme::dusk()
        };
        RowSnapshot::from_cells(
            t.row(0),
            &|x| t.combining(x as u16, 0),
            &theme,
            RowMarks::default(),
            false,
            1.0,
        )
        .segments[0]
            .runs[0]
            .fg
    };
    let theme = Theme::dusk();
    assert_eq!(row(true), theme.ansi[9]);
    assert_eq!(row(false), theme.ansi[1]);
}

#[test]
fn painted_columns_take_the_highlight_colors() {
    let mut t = Terminal::new(TerminalConfig {
        cols: 20,
        rows: 2,
        scrollback: 0,
    });
    t.feed(b"ok ERROR ok");
    let row = RowSnapshot::from_cells_painted(
        t.row(0),
        &|x| t.combining(x as u16, 0),
        &Theme::dusk(),
        RowMarks::default(),
        false,
        1.0,
        &|x| (3..8).contains(&x).then_some((0xff_0000, Some(0x22_0000))),
    );
    let colors: Vec<u32> = row.segments[0].runs.iter().map(|run| run.fg).collect();
    assert!(colors.contains(&0xff_0000));
    assert_eq!(row.backgrounds[0].col, 3);
    assert_eq!(row.backgrounds[0].cols, 5);
}
