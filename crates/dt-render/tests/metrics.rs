//! Cell height as xterm.js computes it in Tabby: the font's ascent plus descent, rounded up,
//! times Tabby's line height of max(1, (size + 2 × padding) / size), rounded down.

use dt_render::cell_height;

#[test]
fn cell_height_matches_xterm_with_tabby_line_padding() {
    // JetBrains Mono at 14 px: ascent 1020 and descent 300 per 1000 units.
    let (ascent, descent) = (14.28, 4.2);
    assert!((cell_height(ascent, descent, 14.0, 0.0) - 19.0).abs() < f32::EPSILON);
    assert!((cell_height(ascent, descent, 14.0, 2.0) - 24.0).abs() < f32::EPSILON);
    // Negative padding never makes lines shorter than the font.
    assert!((cell_height(ascent, descent, 14.0, -3.0) - 19.0).abs() < f32::EPSILON);
}
