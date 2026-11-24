//! Grid shaping with the embedded font.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_render::{Face, GridShaper};
use std::sync::Arc;

const SIZE: f32 = 16.0;

fn ids(shaper: &mut GridShaper, text: &str) -> Vec<u16> {
    shaper
        .shape(Face::Regular, text, SIZE)
        .unwrap()
        .iter()
        .map(|glyph| glyph.id)
        .collect()
}

#[test]
fn ligatures_form_for_common_sequences() {
    let mut shaper = GridShaper::new();
    for text in [
        "->", "!=", "=>", "==", "<=", ">=", "&&", "||", "::", "++", "<-", "!==", "===", "-->",
    ] {
        let plain: Vec<u16> = text
            .chars()
            .flat_map(|ch| ids(&mut shaper, &ch.to_string()))
            .collect();
        assert_ne!(ids(&mut shaper, text), plain, "{text} formed no ligature");
    }
}

#[test]
fn glyphs_stay_on_their_cells() {
    let mut shaper = GridShaper::new();
    let glyphs = shaper.shape(Face::Regular, "a->b", SIZE).unwrap();
    let cells: Vec<u16> = glyphs.iter().map(|glyph| glyph.cell).collect();
    assert_eq!(cells, [0, 1, 2, 3]);
}

#[test]
fn byte_offsets_handle_multibyte_text() {
    let mut shaper = GridShaper::new();
    let glyphs = shaper.shape(Face::Regular, "é→x", SIZE).unwrap();
    let bytes: Vec<u32> = glyphs.iter().map(|glyph| glyph.byte).collect();
    assert_eq!(bytes, [0, 2, 5]);
    assert_eq!(glyphs[2].cell, 2);
}

#[test]
fn combining_mark_stays_in_its_cell() {
    let mut shaper = GridShaper::new();
    let glyphs = shaper.shape(Face::Regular, "e\u{301}", SIZE).unwrap();
    assert!(glyphs.iter().all(|glyph| glyph.cell == 0));
}

#[test]
fn nerd_icon_is_shaped_from_embedded_font() {
    let mut shaper = GridShaper::new();
    let glyphs = shaper.shape(Face::Regular, "\u{f0e7}", SIZE).unwrap();
    assert_eq!(glyphs.len(), 1);
    assert_ne!(glyphs[0].id, 0);
}

#[test]
fn text_outside_the_font_needs_fallback() {
    let mut shaper = GridShaper::new();
    assert!(shaper.shape(Face::Regular, "a界", SIZE).is_none());
    assert!(shaper.shape(Face::Regular, "🦝", SIZE).is_none());
}

#[test]
fn faces_are_distinct() {
    assert_eq!(Face::from_style(false, false), Face::Regular);
    assert_eq!(Face::from_style(true, false), Face::Bold);
    assert_eq!(Face::from_style(false, true), Face::Italic);
    assert_eq!(Face::from_style(true, true), Face::BoldItalic);
}

#[test]
fn cache_reuses_results() {
    let mut shaper = GridShaper::new();
    let first = shaper.shape(Face::Bold, "cached text", SIZE).unwrap();
    let second = shaper.shape(Face::Bold, "cached text", SIZE).unwrap();
    assert!(Arc::ptr_eq(&first, &second));
}

#[test]
fn cache_is_bounded() {
    let mut shaper = GridShaper::new();
    for n in 0..6000 {
        let _ = shaper.shape(Face::Regular, &format!("line {n}"), SIZE);
    }
    assert!(shaper.cache_len() <= 4096);
}

#[test]
fn ligatures_off_keeps_one_glyph_per_character() {
    let mut shaper = GridShaper::new();
    let formed = ids(&mut shaper, "->");
    shaper.set_ligatures(false);
    let plain: Vec<u16> = "->"
        .chars()
        .flat_map(|ch| ids(&mut shaper, &ch.to_string()))
        .collect();
    assert_eq!(ids(&mut shaper, "->"), plain);
    assert_eq!(
        ids(&mut shaper, "!="),
        [ids(&mut shaper, "!"), ids(&mut shaper, "=")].concat()
    );
    shaper.set_ligatures(true);
    assert_eq!(ids(&mut shaper, "->"), formed);
}
