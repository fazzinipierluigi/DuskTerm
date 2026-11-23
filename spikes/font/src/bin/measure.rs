//! Measures the memory and first-glyph cost of one embedded font strategy.

use std::time::Instant;
use swash::FontRef;
use swash::scale::{Render, ScaleContext, Source};
use swash::zeno::Format;

#[cfg(feature = "raw")]
static STYLES: [&[u8]; 4] = [
    include_bytes!("../../assets/Regular.ttf"),
    include_bytes!("../../assets/Bold.ttf"),
    include_bytes!("../../assets/Italic.ttf"),
    include_bytes!("../../assets/BoldItalic.ttf"),
];

#[cfg(feature = "compressed")]
static STYLES: [&[u8]; 4] = [
    include_bytes!("../../assets/Regular.ttf.zst"),
    include_bytes!("../../assets/Bold.ttf.zst"),
    include_bytes!("../../assets/Italic.ttf.zst"),
    include_bytes!("../../assets/BoldItalic.ttf.zst"),
];

fn rss_kib(key: &str) -> u64 {
    std::fs::read_to_string("/proc/self/status")
        .ok()
        .and_then(|text| {
            text.lines()
                .find(|line| line.starts_with(key))
                .and_then(|line| line.split_whitespace().nth(1))
                .and_then(|value| value.parse().ok())
        })
        .unwrap_or(0)
}

#[cfg(feature = "raw")]
fn load(index: usize) -> std::borrow::Cow<'static, [u8]> {
    STYLES[index].into()
}

#[cfg(feature = "compressed")]
fn load(index: usize) -> std::borrow::Cow<'static, [u8]> {
    use std::io::Read;
    let mut decoder = ruzstd::decoding::StreamingDecoder::new(STYLES[index]).expect("valid zstd");
    let mut out = Vec::new();
    decoder.read_to_end(&mut out).expect("decompress");
    out.into()
}

fn main() {
    let styles: usize = std::env::args().nth(1).and_then(|v| v.parse().ok()).unwrap_or(1);
    let (rss_before, anon_before) = (rss_kib("VmRSS:"), rss_kib("RssAnon:"));
    let start = Instant::now();
    let fonts: Vec<_> = (0..styles).map(load).collect();
    let mut context = ScaleContext::new();
    let mut first_glyph_us = 0;
    for (index, bytes) in fonts.iter().enumerate() {
        let font = FontRef::from_index(bytes, 0).expect("valid font");
        let mut scaler = context.builder(font).size(16.0).hint(true).build();
        for ch in "The quick brown fox 0123456789 ->!=\u{f0e7}\u{e0b0}".chars() {
            let glyph = font.charmap().map(ch);
            let image = Render::new(&[Source::Outline]).format(Format::Alpha).render(&mut scaler, glyph);
            assert!(image.is_some() || ch == ' ', "glyph failed for {ch:?}");
            if index == 0 && first_glyph_us == 0 {
                first_glyph_us = start.elapsed().as_micros();
            }
        }
    }
    println!(
        "{}",
        serde_json::json!({
            "styles_loaded": styles,
            "first_glyph_us": first_glyph_us,
            "all_glyphs_us": start.elapsed().as_micros(),
            "rss_delta_kib": rss_kib("VmRSS:").saturating_sub(rss_before),
            "anon_delta_kib": rss_kib("RssAnon:").saturating_sub(anon_before),
        })
    );
}
