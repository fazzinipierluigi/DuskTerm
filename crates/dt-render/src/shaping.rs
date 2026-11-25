//! Shapes grid text with the embedded font. Ligatures form unless turned off, as Tabby's
//! `terminal.ligatures` setting.

use crate::fonts::FONT_DATA;
use std::collections::HashMap;
use std::sync::Arc;
use swash::FontRef;
use swash::shape::ShapeContext;
use unicode_width::UnicodeWidthChar;

const MAX_CACHED: usize = 4096;

/// One of the embedded font styles.
#[derive(Clone, Copy, Debug, Eq, Hash, PartialEq)]
pub enum Face {
    Regular,
    Bold,
    Italic,
    BoldItalic,
}

impl Face {
    #[must_use]
    pub const fn from_style(bold: bool, italic: bool) -> Self {
        match (bold, italic) {
            (false, false) => Self::Regular,
            (true, false) => Self::Bold,
            (false, true) => Self::Italic,
            (true, true) => Self::BoldItalic,
        }
    }

    const fn index(self) -> usize {
        match self {
            Self::Regular => 0,
            Self::Bold => 1,
            Self::Italic => 2,
            Self::BoldItalic => 3,
        }
    }
}

/// A glyph placed relative to its grid cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlacedGlyph {
    pub id: u16,
    /// Cell offset from the start of the text.
    pub cell: u16,
    /// Source byte offset, used to find the style run.
    pub byte: u32,
    pub x: f32,
    pub y: f32,
}

/// Font features that join characters into one glyph.
const NO_LIGATURES: [(&str, u16); 3] = [("liga", 0), ("calt", 0), ("dlig", 0)];

/// Shaper with a bounded result cache.
pub struct GridShaper {
    context: ShapeContext,
    cache: HashMap<(Face, u32, Box<str>), Arc<[PlacedGlyph]>>,
    ligatures: bool,
}

impl Default for GridShaper {
    fn default() -> Self {
        Self {
            context: ShapeContext::new(),
            cache: HashMap::new(),
            ligatures: true,
        }
    }
}

impl GridShaper {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Turns ligatures on or off. Shaped text is dropped when the setting changes.
    pub fn set_ligatures(&mut self, ligatures: bool) {
        if self.ligatures != ligatures {
            self.ligatures = ligatures;
            self.cache.clear();
        }
    }

    #[must_use]
    pub fn cache_len(&self) -> usize {
        self.cache.len()
    }

    /// Shapes single-width text. Returns `None` if the embedded font lacks a character.
    #[hotpath::measure]
    pub fn shape(&mut self, face: Face, text: &str, font_size: f32) -> Option<Arc<[PlacedGlyph]>> {
        if !crate::fonts::uses_embedded() {
            return None;
        }
        let size_key = font_size.to_bits();
        if let Some(found) = self.cache.get(&(face, size_key, Box::from(text))) {
            return Some(found.clone());
        }
        let font = FontRef::from_index(FONT_DATA[face.index()], 0)?;
        let charmap = font.charmap();
        if text.chars().any(|ch| charmap.map(ch) == 0) {
            return None;
        }
        let mut cells = Vec::with_capacity(text.len());
        let mut cell = 0_u16;
        for (byte, ch) in text.char_indices() {
            cells.push((byte as u32, cell));
            if !is_mark(ch) {
                cell = cell.saturating_add(1);
            }
        }
        let cell_of = |byte: u32| match cells.binary_search_by_key(&byte, |entry| entry.0) {
            Ok(index) => cells[index].1,
            Err(index) => cells[index.saturating_sub(1)].1,
        };
        let builder = self.context.builder(font).size(font_size);
        let mut shaper = if self.ligatures {
            builder.build()
        } else {
            builder.features(NO_LIGATURES).build()
        };
        shaper.add_str(text);
        let mut placed = Vec::with_capacity(text.len());
        shaper.shape_with(|cluster| {
            let byte = cluster.source.start;
            let mut pen = 0.0;
            for glyph in cluster.glyphs {
                placed.push(PlacedGlyph {
                    id: glyph.id,
                    cell: cell_of(byte),
                    byte,
                    x: pen + glyph.x,
                    y: glyph.y,
                });
                pen += glyph.advance;
            }
        });
        let placed: Arc<[PlacedGlyph]> = placed.into();
        if self.cache.len() >= MAX_CACHED {
            self.cache.clear();
        }
        self.cache
            .insert((face, size_key, Box::from(text)), placed.clone());
        Some(placed)
    }
}

fn is_mark(ch: char) -> bool {
    ch.width() == Some(0)
}
