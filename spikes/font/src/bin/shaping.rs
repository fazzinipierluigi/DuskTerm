//! Verifies Nerd Font cell width, ligatures, and CJK and emoji fallback.

use cosmic_text::{Attrs, Buffer, Family, FontSystem, Metrics, Shaping, fontdb};
use serde_json::json;
use std::sync::Arc;
use swash::FontRef;
use swash::shape::ShapeContext;

static REGULAR: &[u8] = include_bytes!("../../assets/Regular.ttf");
const FAMILY: &str = "JetBrainsMono Nerd Font Mono";

fn glyphs(system: &mut FontSystem, text: &str) -> Vec<(u16, f32, fontdb::ID)> {
    let mut buffer = Buffer::new(system, Metrics::new(16.0, 19.0));
    buffer.set_size(system, Some(800.0), Some(40.0));
    let attrs = Attrs::new().family(Family::Name(FAMILY));
    buffer.set_text(system, text, &attrs, Shaping::Advanced, None);
    buffer.shape_until_scroll(system, false);
    buffer
        .layout_runs()
        .flat_map(|run| run.glyphs.iter().map(|g| (g.glyph_id, g.w, g.font_id)).collect::<Vec<_>>())
        .collect()
}

fn main() {
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    let embedded = db.load_font_source(fontdb::Source::Binary(Arc::new(REGULAR)));
    let embedded = embedded[0];
    let mut system = FontSystem::new_with_locale_and_db("en-US".into(), db);
    let cell = glyphs(&mut system, "M")[0].1;
    let icons = ['\u{f0e7}', '\u{e0b0}', '\u{f07b}', '\u{e725}'];
    let icon_cells: Vec<bool> = icons
        .iter()
        .map(|icon| {
            let shaped = glyphs(&mut system, &icon.to_string());
            shaped.len() == 1 && shaped[0].0 != 0 && shaped[0].2 == embedded && (shaped[0].1 - cell).abs() < 0.01
        })
        .collect();
    let arrow = glyphs(&mut system, "->");
    let _ = arrow;
    let samples = ["->", "!=", "==", "=>", "<=", "&&"];
    let substituted = |ids: &[u16], text: &str, plain: &dyn Fn(char) -> u16| {
        ids.len() == text.chars().count() && ids.iter().zip(text.chars()).any(|(id, ch)| *id != plain(ch))
    };
    let font = FontRef::from_index(REGULAR, 0).expect("valid font");
    let charmap = font.charmap();
    let plain = |ch: char| charmap.map(ch);
    let mut context = ShapeContext::new();
    let swash_ok: Vec<bool> = samples
        .iter()
        .map(|text| {
            let mut shaper = context.builder(font).build();
            shaper.add_str(text);
            let mut ids = Vec::new();
            shaper.shape_with(|cluster| ids.extend(cluster.glyphs.iter().map(|g| g.id)));
            substituted(&ids, text, &plain)
        })
        .collect();
    let cosmic_ok: Vec<bool> = samples
        .iter()
        .map(|text| {
            let ids: Vec<u16> = glyphs(&mut system, text).iter().map(|g| g.0).collect();
            substituted(&ids, text, &plain)
        })
        .collect();
    let cjk_available = std::process::Command::new("fc-list")
        .arg(":charset=754c")
        .output()
        .is_ok_and(|output| !output.stdout.is_empty());
    let cjk = glyphs(&mut system, "界");
    let emoji = glyphs(&mut system, "🦝");
    let fallback = |shaped: &[(u16, f32, fontdb::ID)]| shaped.iter().all(|g| g.0 != 0 && g.2 != embedded);
    println!(
        "{}",
        json!({
            "evidence": "measured",
            "cell_width_px": cell,
            "nerd_icons_single_cell": icon_cells.iter().all(|ok| *ok),
            "nerd_icons_checked": icons.iter().map(|c| format!("U+{:04X}", *c as u32)).collect::<Vec<_>>(),
            "ligature_samples": samples,
            "ligatures_swash": swash_ok,
            "ligatures_cosmic_text_buffer": cosmic_ok,
            "cjk_fallback": if cjk_available { json!(fallback(&cjk)) } else { json!("unverified: no CJK font installed") },
            "emoji_fallback": fallback(&emoji),
        })
    );
}
