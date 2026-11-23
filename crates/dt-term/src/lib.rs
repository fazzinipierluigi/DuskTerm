//! UI-free terminal state machine: `vte` parsing, grid, modes and replies.
#![allow(
    clippy::cast_possible_truncation,
    clippy::cast_possible_wrap,
    clippy::cast_sign_loss,
    reason = "grid coordinates are bounded to u16 at the terminal boundary"
)]
#![allow(clippy::must_use_candidate, reason = "accessors are self-explanatory")]
#![allow(
    clippy::struct_excessive_bools,
    reason = "terminal modes are independent flags"
)]

mod cell;
mod grid;
mod history;
mod integration;
mod modes;
mod performer;
mod reflow;
mod selection;
mod style;
mod terminal;

pub use cell::Cell;
pub use integration::CommandBlock;
pub use modes::{CursorShape, CursorState, Modes, MouseMode};
pub use selection::{Point, Selection, SelectionKind, SelectionRange};
pub use style::{
    BLINK, BOLD, DEFAULT_COLOR, DIM, HIDDEN, INVERSE, ITALIC, STRIKE, Style, UNDERLINE, indexed,
    rgb,
};
pub use terminal::{Damage, TermEvent, Terminal, TerminalConfig};
