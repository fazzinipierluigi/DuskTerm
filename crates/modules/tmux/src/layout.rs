//! tmux window layouts (`#{window_layout}`, `%layout-change`) as split trees.
//!
//! A layout is `<checksum>,<cell>`: the checksum is four hex digits over the rest. A cell is
//! `<cols>x<rows>,<x>,<y>` followed by `,<pane id>` for a pane, `{…}` for cells side by side or
//! `[…]` for cells one above the other, the children separated by commas.

use crate::TmuxError;

/// Nesting deeper than this is refused; tmux's own panes stop far earlier.
const MAX_DEPTH: usize = 64;

/// A window's panes.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LayoutNode {
    Pane {
        id: u32,
        cols: u16,
        rows: u16,
    },
    /// `vertical`: children side by side, split by vertical dividers (`{…}`). Each child comes
    /// with its size along the split: columns when `vertical`, else rows.
    Split {
        vertical: bool,
        children: Vec<(Self, u16)>,
    },
}

impl LayoutNode {
    /// Pane ids, left to right and top to bottom.
    #[must_use]
    pub fn panes(&self) -> Vec<u32> {
        let mut out = Vec::new();
        self.collect(&mut out);
        out
    }

    fn collect(&self, out: &mut Vec<u32>) {
        match self {
            Self::Pane { id, .. } => out.push(*id),
            Self::Split { children, .. } => {
                for (child, _) in children {
                    child.collect(out);
                }
            }
        }
    }

    /// The cell size of this node, dividers included.
    #[must_use]
    pub fn size(&self) -> (u16, u16) {
        match self {
            Self::Pane { cols, rows, .. } => (*cols, *rows),
            Self::Split { vertical, children } => {
                let sizes = children.iter().map(|(child, _)| child.size());
                let gaps = u16::try_from(children.len().saturating_sub(1)).unwrap_or(u16::MAX);
                if *vertical {
                    let cols = sizes
                        .clone()
                        .fold(gaps, |sum, (c, _)| sum.saturating_add(c));
                    (cols, sizes.map(|(_, r)| r).max().unwrap_or(0))
                } else {
                    let rows = sizes
                        .clone()
                        .fold(gaps, |sum, (_, r)| sum.saturating_add(r));
                    (sizes.map(|(c, _)| c).max().unwrap_or(0), rows)
                }
            }
        }
    }
}

/// tmux's layout checksum of `body`, the text after `<checksum>,`.
#[must_use]
pub fn checksum(body: &str) -> u16 {
    body.bytes().fold(0u16, |sum, byte| {
        let rotated = (sum >> 1) | ((sum & 1) << 15);
        rotated.wrapping_add(u16::from(byte))
    })
}

/// Reads a layout string, checking its checksum.
///
/// # Errors
/// [`TmuxError::Checksum`] when the checksum does not match, [`TmuxError::Layout`] when the
/// text is not a layout.
pub fn parse_layout(layout: &str) -> Result<LayoutNode, TmuxError> {
    let (sum, body) = layout.split_once(',').ok_or(TmuxError::Layout)?;
    if sum.len() != 4 {
        return Err(TmuxError::Layout);
    }
    let sum = u16::from_str_radix(sum, 16).map_err(|_| TmuxError::Layout)?;
    if sum != checksum(body) {
        return Err(TmuxError::Checksum);
    }
    let mut reader = Reader {
        text: body.as_bytes(),
        at: 0,
    };
    let (node, _, _) = reader.cell(0)?;
    if reader.at != reader.text.len() {
        return Err(TmuxError::Layout);
    }
    Ok(node)
}

struct Reader<'a> {
    text: &'a [u8],
    at: usize,
}

impl Reader<'_> {
    fn peek(&self) -> Option<u8> {
        self.text.get(self.at).copied()
    }

    fn eat(&mut self, byte: u8) -> Result<(), TmuxError> {
        if self.peek() == Some(byte) {
            self.at += 1;
            Ok(())
        } else {
            Err(TmuxError::Layout)
        }
    }

    fn number(&mut self) -> Result<u32, TmuxError> {
        let start = self.at;
        while self.peek().is_some_and(|b| b.is_ascii_digit()) {
            self.at += 1;
        }
        std::str::from_utf8(&self.text[start..self.at])
            .ok()
            .and_then(|digits| digits.parse().ok())
            .ok_or(TmuxError::Layout)
    }

    fn size(&mut self) -> Result<u16, TmuxError> {
        u16::try_from(self.number()?).map_err(|_| TmuxError::Layout)
    }

    /// A cell with its declared size.
    fn cell(&mut self, depth: usize) -> Result<(LayoutNode, u16, u16), TmuxError> {
        if depth > MAX_DEPTH {
            return Err(TmuxError::Layout);
        }
        let cols = self.size()?;
        self.eat(b'x')?;
        let rows = self.size()?;
        self.eat(b',')?;
        self.number()?;
        self.eat(b',')?;
        self.number()?;
        let (vertical, close) = match self.peek() {
            Some(b',') => {
                self.at += 1;
                let id = self.number()?;
                return Ok((LayoutNode::Pane { id, cols, rows }, cols, rows));
            }
            Some(b'{') => (true, b'}'),
            Some(b'[') => (false, b']'),
            _ => return Err(TmuxError::Layout),
        };
        self.at += 1;
        let mut children = Vec::new();
        loop {
            let (child, child_cols, child_rows) = self.cell(depth + 1)?;
            children.push((child, if vertical { child_cols } else { child_rows }));
            match self.peek() {
                Some(b',') => self.at += 1,
                Some(byte) if byte == close => {
                    self.at += 1;
                    break;
                }
                _ => return Err(TmuxError::Layout),
            }
        }
        if children.len() < 2 {
            return Err(TmuxError::Layout);
        }
        Ok((LayoutNode::Split { vertical, children }, cols, rows))
    }
}
