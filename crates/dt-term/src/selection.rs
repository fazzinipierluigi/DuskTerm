//! Selection model. Points use absolute line numbers, so they survive scrolling.

/// A cell in absolute coordinates.
#[derive(Clone, Copy, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub struct Point {
    pub line: u64,
    pub col: u16,
}

/// How a selection expands.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum SelectionKind {
    #[default]
    Cell,
    Word,
    Line,
    Block,
}

/// An in-progress or finished selection.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Selection {
    pub(crate) anchor: Point,
    pub(crate) head: Point,
    pub(crate) kind: SelectionKind,
}

impl Selection {
    pub const fn start(point: Point, kind: SelectionKind) -> Self {
        Self {
            anchor: point,
            head: point,
            kind,
        }
    }

    pub const fn update(&mut self, point: Point) {
        self.head = point;
    }

    pub const fn kind(&self) -> SelectionKind {
        self.kind
    }

    /// True when the selection covers a single unexpanded cell.
    pub fn is_empty(&self) -> bool {
        self.kind == SelectionKind::Cell && self.anchor == self.head
    }
}

/// A normalized selection, ready for hit testing.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SelectionRange {
    pub start: Point,
    pub end: Point,
    pub block: bool,
}

impl SelectionRange {
    pub fn contains(&self, point: Point) -> bool {
        if self.block {
            (self.start.line..=self.end.line).contains(&point.line)
                && (self.start.col..=self.end.col).contains(&point.col)
        } else {
            self.start <= point && point <= self.end
        }
    }
}

pub(crate) fn is_word_char(ch: char) -> bool {
    !ch.is_whitespace()
        && !matches!(
            ch,
            '"' | '\'' | '`' | '(' | ')' | '[' | ']' | '{' | '}' | '<' | '>' | '|' | ',' | ';'
        )
}
