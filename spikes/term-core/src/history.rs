//! Scrollback stored as LZ4-compressed blocks of text and style metadata.

use crate::grid::{Cell, Row, Style};
use std::collections::VecDeque;

const BLOCK_LINES: usize = 256;
const SPACER: char = '\0';

struct Block {
    text: Box<[u8]>,
    meta: Box<[u8]>,
    lines: usize,
}

pub(crate) struct History {
    limit: usize,
    blocks: VecDeque<Block>,
    open_text: Vec<u8>,
    open_meta: Vec<u8>,
    open_lines: usize,
    skip: usize,
    len: usize,
}

fn put_varint(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

fn get_varint(input: &[u8], pos: &mut usize) -> usize {
    let (mut value, mut shift) = (0, 0);
    loop {
        let byte = input[*pos];
        *pos += 1;
        value |= usize::from(byte & 0x7f) << shift;
        if byte & 0x80 == 0 {
            return value;
        }
        shift += 7;
    }
}

fn get_u32(input: &[u8], pos: &mut usize) -> u32 {
    let value = u32::from_le_bytes([input[*pos], input[*pos + 1], input[*pos + 2], input[*pos + 3]]);
    *pos += 4;
    value
}

fn encode(row: &Row, text: &mut Vec<u8>, meta: &mut Vec<u8>) {
    let mut count = row.cells.len();
    if !row.wrapped {
        while count > 0 && row.cells[count - 1].is_blank() {
            count -= 1;
        }
    }
    let cells = &row.cells[..count];
    put_varint(meta, count);
    meta.push(u8::from(row.wrapped) | (u8::from(row.wide_pad) << 1));

    let mut spans: Vec<(Style, usize)> = Vec::new();
    for cell in cells {
        match spans.last_mut() {
            Some((style, run)) if *style == cell.style => *run += 1,
            _ => spans.push((cell.style, 1)),
        }
    }
    put_varint(meta, spans.len());
    for (style, run) in spans {
        meta.extend_from_slice(&style.fg.to_le_bytes());
        meta.extend_from_slice(&style.bg.to_le_bytes());
        meta.extend_from_slice(&style.flags.to_le_bytes());
        put_varint(meta, run);
    }

    let extras: Vec<_> = cells
        .iter()
        .enumerate()
        .filter_map(|(index, cell)| cell.extra.as_ref().map(|extra| (index, extra)))
        .collect();
    put_varint(meta, extras.len());
    for (index, extra) in extras {
        put_varint(meta, index);
        put_varint(meta, extra.len());
        meta.extend_from_slice(extra.as_bytes());
    }

    let mut buffer = [0; 4];
    for cell in cells {
        let ch = if cell.spacer { SPACER } else { cell.ch };
        text.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
    }
}

fn decode(text: &[u8], meta: &[u8], lines: usize) -> Vec<Row> {
    let mut chars = std::str::from_utf8(text).expect("history text is UTF-8").chars();
    let mut pos = 0;
    let mut rows = Vec::with_capacity(lines);
    for _ in 0..lines {
        let count = get_varint(meta, &mut pos);
        let wrapped = meta[pos] & 1 != 0;
        let wide_pad = meta[pos] & 2 != 0;
        pos += 1;
        let mut cells = vec![Cell::default(); count];
        let spans = get_varint(meta, &mut pos);
        let mut at = 0;
        for _ in 0..spans {
            let fg = get_u32(meta, &mut pos);
            let bg = get_u32(meta, &mut pos);
            let flags = u16::from_le_bytes([meta[pos], meta[pos + 1]]);
            pos += 2;
            let run = get_varint(meta, &mut pos);
            for cell in &mut cells[at..at + run] {
                cell.style = Style { fg, bg, flags };
            }
            at += run;
        }
        for _ in 0..get_varint(meta, &mut pos) {
            let index = get_varint(meta, &mut pos);
            let len = get_varint(meta, &mut pos);
            let extra = std::str::from_utf8(&meta[pos..pos + len]).expect("extra is UTF-8");
            cells[index].extra = Some(extra.into());
            pos += len;
        }
        for index in 0..count {
            let ch = chars.next().expect("history text matches cell count");
            if ch == SPACER {
                cells[index].spacer = true;
                if index > 0 {
                    cells[index - 1].wide = true;
                }
            } else {
                cells[index].ch = ch;
            }
        }
        rows.push(Row { cells, wrapped, wide_pad });
    }
    rows
}

impl History {
    pub(crate) fn new(limit: usize) -> Self {
        Self {
            limit,
            blocks: VecDeque::new(),
            open_text: Vec::new(),
            open_meta: Vec::new(),
            open_lines: 0,
            skip: 0,
            len: 0,
        }
    }

    pub(crate) const fn len(&self) -> usize {
        self.len
    }

    pub(crate) const fn limit(&self) -> usize {
        self.limit
    }

    pub(crate) fn push(&mut self, row: &Row) {
        if self.limit == 0 {
            return;
        }
        encode(row, &mut self.open_text, &mut self.open_meta);
        self.open_lines += 1;
        self.len += 1;
        if self.open_lines == BLOCK_LINES {
            self.seal();
        }
        while self.len > self.limit {
            self.len -= 1;
            self.skip += 1;
            if let Some(lines) = self.blocks.front().map(|block| block.lines)
                && self.skip >= lines
            {
                self.skip -= lines;
                self.blocks.pop_front();
            }
        }
    }

    fn seal(&mut self) {
        let text = lz4_flex::compress_prepend_size(&self.open_text).into_boxed_slice();
        let meta = lz4_flex::compress_prepend_size(&self.open_meta).into_boxed_slice();
        self.blocks.push_back(Block { text, meta, lines: self.open_lines });
        self.open_text.clear();
        self.open_meta.clear();
        self.open_lines = 0;
    }

    fn decode_block(block: &Block) -> Vec<Row> {
        let text = lz4_flex::decompress_size_prepended(&block.text).expect("valid text block");
        let meta = lz4_flex::decompress_size_prepended(&block.meta).expect("valid meta block");
        decode(&text, &meta, block.lines)
    }

    pub(crate) fn row(&self, line: usize) -> Row {
        assert!(line < self.len, "history line out of range");
        let mut at = line + self.skip;
        for block in &self.blocks {
            if at < block.lines {
                return Self::decode_block(block).swap_remove(at);
            }
            at -= block.lines;
        }
        decode(&self.open_text, &self.open_meta, self.open_lines).swap_remove(at)
    }

    pub(crate) fn rows(&self) -> Vec<Row> {
        let mut rows = Vec::with_capacity(self.len + self.skip);
        for block in &self.blocks {
            rows.extend(Self::decode_block(block));
        }
        rows.extend(decode(&self.open_text, &self.open_meta, self.open_lines));
        rows.drain(..self.skip);
        rows
    }

    #[must_use]
    pub(crate) fn heap_bytes(&self) -> usize {
        let sealed: usize = self.blocks.iter().map(|block| block.text.len() + block.meta.len()).sum();
        sealed + self.open_text.capacity() + self.open_meta.capacity()
    }
}
