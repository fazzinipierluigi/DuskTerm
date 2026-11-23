//! Throwaway compact grid spike: own grid and scrollback on the `vte` parser.

pub mod fixtures;
mod grid;
mod history;
mod parser;

pub use grid::{BOLD, Cell, DEFAULT_COLOR, INVERSE, ITALIC, Row, Style, UNDERLINE, indexed, rgb};
pub use parser::{Damage, Terminal};
