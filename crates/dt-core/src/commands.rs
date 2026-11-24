//! Named application actions.

use crate::default_hotkeys::ACTIONS;

/// A built-in action with its default key sequences.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct Action {
    pub id: &'static str,
    pub title: &'static str,
    pub keys: &'static [&'static str],
}

/// All built-in actions.
#[must_use]
pub const fn actions() -> &'static [Action] {
    ACTIONS
}

/// Finds an action by id.
#[must_use]
pub fn action(id: &str) -> Option<&'static Action> {
    ACTIONS.iter().find(|entry| entry.id == id)
}
