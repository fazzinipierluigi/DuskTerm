//! Scrollback stored as LZ4-compressed blocks of text and style metadata.

use crate::cell::{COMBINING, Cell, SPACER, WIDE};
use crate::grid::Row;
use crate::style::STYLE_MASK;
use std::cell::RefCell;
use std::collections::VecDeque;

const BLOCK_ROWS: usize = 256;
const SPACER_CHAR: char = '\0';

struct Block {
    id: u64,
    text: Box<[u8]>,
    meta: Box<[u8]>,
    rows: usize,
}

pub(crate) struct History {
    limit: usize,
    blocks: VecDeque<Block>,
    open_text: Vec<u8>,
    open_meta: Vec<u8>,
    open_rows: usize,
    skip: usize,
    len: usize,
    next_id: u64,
    total: u64,
    cache: RefCell<Option<(u64, Vec<Row>)>>,
}

fn put_varint(out: &mut Vec<u8>, mut value: usize) {
    while value >= 0x80 {
        out.push((value as u8) | 0x80);
        value >>= 7;
    }
    out.push(value as u8);
}

struct Reader<'a> {
    data: &'a [u8],
    pos: usize,
}

impl Reader<'_> {
    fn byte(&mut self) -> Option<u8> {
        let value = *self.data.get(self.pos)?;
        self.pos += 1;
        Some(value)
    }

    fn varint(&mut self) -> Option<usize> {
        let (mut value, mut shift) = (0_usize, 0);
        loop {
            let byte = self.byte()?;
            value |= usize::from(byte & 0x7f).checked_shl(shift)?;
            if byte & 0x80 == 0 {
                return Some(value);
            }
            shift += 7;
        }
    }

    fn bytes(&mut self, count: usize) -> Option<&[u8]> {
        let slice = self.data.get(self.pos..self.pos.checked_add(count)?)?;
        self.pos += count;
        Some(slice)
    }

    fn u32(&mut self) -> Option<u32> {
        let raw: [u8; 4] = self.bytes(4)?.try_into().ok()?;
        Some(u32::from_le_bytes(raw))
    }

    fn u16(&mut self) -> Option<u16> {
        let raw: [u8; 2] = self.bytes(2)?.try_into().ok()?;
        Some(u16::from_le_bytes(raw))
    }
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

    let key = |cell: &Cell| (cell.fg, cell.bg, cell.flags & STYLE_MASK, cell.link);
    let mut spans: Vec<((u32, u32, u16, u16), usize)> = Vec::new();
    for cell in cells {
        match spans.last_mut() {
            Some((style, run)) if *style == key(cell) => *run += 1,
            _ => spans.push((key(cell), 1)),
        }
    }
    put_varint(meta, spans.len());
    for ((fg, bg, flags, link), run) in spans {
        meta.extend_from_slice(&fg.to_le_bytes());
        meta.extend_from_slice(&bg.to_le_bytes());
        meta.extend_from_slice(&flags.to_le_bytes());
        meta.extend_from_slice(&link.to_le_bytes());
        put_varint(meta, run);
    }

    let extras: Vec<_> = row
        .extras
        .iter()
        .filter(|(x, _)| usize::from(*x) < count)
        .collect();
    put_varint(meta, extras.len());
    for (x, extra) in extras {
        put_varint(meta, usize::from(*x));
        put_varint(meta, extra.len());
        meta.extend_from_slice(extra.as_bytes());
    }

    let mut buffer = [0; 4];
    for cell in cells {
        let ch = if cell.is_spacer() {
            SPACER_CHAR
        } else {
            cell.ch
        };
        text.extend_from_slice(ch.encode_utf8(&mut buffer).as_bytes());
    }
}

fn decode_row(chars: &mut std::str::Chars<'_>, meta: &mut Reader<'_>) -> Option<Row> {
    let count = meta.varint()?;
    let flags = meta.byte()?;
    let mut cells = vec![Cell::default(); count];
    let mut at = 0_usize;
    for _ in 0..meta.varint()? {
        let (fg, bg, style, link) = (meta.u32()?, meta.u32()?, meta.u16()?, meta.u16()?);
        let run = meta.varint()?;
        for cell in cells.get_mut(at..at.checked_add(run)?)? {
            cell.fg = fg;
            cell.bg = bg;
            cell.flags = style;
            cell.link = link;
        }
        at += run;
    }
    let mut extras = Vec::new();
    for _ in 0..meta.varint()? {
        let x = meta.varint()?;
        let length = meta.varint()?;
        let extra = std::str::from_utf8(meta.bytes(length)?).ok()?;
        cells.get_mut(x)?.flags |= COMBINING;
        extras.push((x as u16, extra.into()));
    }
    for index in 0..count {
        let ch = chars.next()?;
        if ch == SPACER_CHAR {
            cells[index].flags |= SPACER;
            if index > 0 {
                cells[index - 1].flags |= WIDE;
            }
        } else {
            cells[index].ch = ch;
        }
    }
    Some(Row {
        cells,
        extras,
        wrapped: flags & 1 != 0,
        wide_pad: flags & 2 != 0,
    })
}

fn decode(text: &[u8], meta: &[u8], rows: usize) -> Vec<Row> {
    let Ok(text) = std::str::from_utf8(text) else {
        return Vec::new();
    };
    let mut chars = text.chars();
    let mut reader = Reader { data: meta, pos: 0 };
    let mut out = Vec::with_capacity(rows);
    for _ in 0..rows {
        let Some(row) = decode_row(&mut chars, &mut reader) else {
            tracing::error!("corrupt scrollback block");
            break;
        };
        out.push(row);
    }
    out
}

fn decode_block(block: &Block) -> Vec<Row> {
    let text = lz4_flex::decompress_size_prepended(&block.text);
    let meta = lz4_flex::decompress_size_prepended(&block.meta);
    let (Ok(text), Ok(meta)) = (text, meta) else {
        tracing::error!("corrupt scrollback block");
        return Vec::new();
    };
    decode(&text, &meta, block.rows)
}

impl History {
    pub fn new(limit: usize) -> Self {
        Self {
            limit,
            blocks: VecDeque::new(),
            open_text: Vec::new(),
            open_meta: Vec::new(),
            open_rows: 0,
            skip: 0,
            len: 0,
            next_id: 0,
            total: 0,
            cache: RefCell::new(None),
        }
    }

    pub const fn len(&self) -> usize {
        self.len
    }

    pub const fn limit(&self) -> usize {
        self.limit
    }

    /// Rows ever pushed, used as the absolute line of the screen top.
    pub const fn total(&self) -> u64 {
        self.total
    }

    /// Clears stored rows and keeps absolute line numbering.
    pub fn clear(&mut self) {
        let total = self.total;
        *self = Self::new(self.limit);
        self.total = total;
    }

    pub fn push(&mut self, row: &Row) {
        self.total += 1;
        if self.limit == 0 {
            return;
        }
        encode(row, &mut self.open_text, &mut self.open_meta);
        self.open_rows += 1;
        self.len += 1;
        if let Ok(mut cache) = self.cache.try_borrow_mut()
            && cache.as_ref().is_some_and(|(id, _)| *id == self.next_id)
        {
            *cache = None;
        }
        if self.open_rows == BLOCK_ROWS {
            self.seal();
        }
        while self.len > self.limit {
            self.len -= 1;
            self.skip += 1;
            if let Some(rows) = self.blocks.front().map(|block| block.rows)
                && self.skip >= rows
            {
                self.skip -= rows;
                self.blocks.pop_front();
            }
        }
    }

    fn seal(&mut self) {
        let text = lz4_flex::compress_prepend_size(&self.open_text).into_boxed_slice();
        let meta = lz4_flex::compress_prepend_size(&self.open_meta).into_boxed_slice();
        self.blocks.push_back(Block {
            id: self.next_id,
            text,
            meta,
            rows: self.open_rows,
        });
        self.next_id += 1;
        self.open_text.clear();
        self.open_meta.clear();
        self.open_rows = 0;
    }

    /// Returns one row, keeping the most recently decoded block cached.
    pub fn row(&self, line: usize) -> Option<Row> {
        if line >= self.len {
            return None;
        }
        let mut at = line + self.skip;
        let mut wanted = None;
        for block in &self.blocks {
            if at < block.rows {
                wanted = Some(block);
                break;
            }
            at -= block.rows;
        }
        let id = wanted.map_or(self.next_id, |block| block.id);
        let mut cache = self.cache.try_borrow_mut().ok()?;
        if cache.as_ref().is_none_or(|(cached, _)| *cached != id) {
            let rows = match wanted {
                Some(block) => decode_block(block),
                None => decode(&self.open_text, &self.open_meta, self.open_rows),
            };
            *cache = Some((id, rows));
        }
        cache.as_ref().and_then(|(_, rows)| rows.get(at).cloned())
    }

    /// Drops the decoded block cache.
    pub fn release_cache(&self) {
        if let Ok(mut cache) = self.cache.try_borrow_mut() {
            *cache = None;
        }
    }

    /// Visits every row in order without keeping decoded blocks.
    pub fn for_each(&self, mut visit: impl FnMut(&Row)) {
        let mut skip = self.skip;
        for block in &self.blocks {
            for row in decode_block(block).iter().skip(skip) {
                visit(row);
            }
            skip = skip.saturating_sub(block.rows);
        }
        for row in decode(&self.open_text, &self.open_meta, self.open_rows)
            .iter()
            .skip(skip)
        {
            visit(row);
        }
    }

    /// Consumes the history in order, freeing each block as soon as it is decoded.
    pub fn drain(mut self, mut visit: impl FnMut(&Row)) {
        let mut skip = self.skip;
        while let Some(block) = self.blocks.pop_front() {
            let rows = decode_block(&block);
            let count = block.rows;
            drop(block);
            for row in rows.iter().skip(skip) {
                visit(row);
            }
            skip = skip.saturating_sub(count);
        }
        for row in decode(&self.open_text, &self.open_meta, self.open_rows)
            .iter()
            .skip(skip)
        {
            visit(row);
        }
    }
}
