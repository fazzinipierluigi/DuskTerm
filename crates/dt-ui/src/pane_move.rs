//! A pane dragged out of its tab (owner, 2026-11-27): dropped on the tab bar it becomes a tab of
//! its own, dropped on another tab it docks on the right of that tab's focused pane, dropped
//! outside the window it leaves for a new window. The pane's value moves as it is, so its
//! terminal keeps running; a tab left with no pane is closed.

use crate::split::{Direction, PaneId, SplitTree};
use crate::tabs::{TabId, TabSet};

/// A tab that holds a tree of panes.
pub trait PaneTab<T> {
    fn tree(&self) -> &SplitTree<T>;
    fn tree_mut(&mut self) -> &mut SplitTree<T>;
}

/// Where a pane dragged out of its tab goes in the same window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A new tab, after the others.
    NewTab,
    /// Beside the focused pane of this tab.
    Tab(TabId),
}

/// A pane that moved: the tab it is in now (shown), and its old tab when it was the last pane.
#[derive(Debug)]
pub struct Moved<U> {
    pub tab: TabId,
    pub closed: Option<U>,
}

/// Moves pane `pane` of tab `from` to `to`, building a new tab with `new_tab`. Returns `None`,
/// changing nothing, when the pane or the destination tab is missing, when the destination is
/// its own tab, or when the pane is alone in its tab and asked for a new tab (it has one).
pub fn move_to_tab<T, U: PaneTab<T>>(
    tabs: &mut TabSet<U>,
    from: TabId,
    pane: PaneId,
    to: Destination,
    new_tab: impl FnOnce(SplitTree<T>) -> U,
) -> Option<Moved<U>> {
    let source = tabs.get(from)?.tree();
    source.get(pane)?;
    match to {
        Destination::NewTab if source.len() < 2 => return None,
        Destination::Tab(target) if target == from || tabs.get(target).is_none() => return None,
        Destination::NewTab | Destination::Tab(_) => {}
    }
    let (value, closed) = take_pane(tabs, from, pane)?;
    let tab = match to {
        Destination::NewTab => tabs.add(new_tab(SplitTree::new(value))),
        Destination::Tab(target) => {
            let tree = tabs.get_mut(target)?.tree_mut();
            let focused = tree.focused()?;
            tree.split(focused, Direction::Right, value)?;
            tabs.activate(target);
            target
        }
    };
    Some(Moved { tab, closed })
}

/// Takes pane `pane` out of tab `from`, for a move elsewhere. A tab left empty is closed and
/// returned with it.
pub fn take_pane<T, U: PaneTab<T>>(
    tabs: &mut TabSet<U>,
    from: TabId,
    pane: PaneId,
) -> Option<(T, Option<U>)> {
    let value = tabs.get_mut(from)?.tree_mut().close(pane)?;
    let empty = tabs.get(from).is_some_and(|tab| tab.tree().is_empty());
    let closed = if empty { tabs.close(from) } else { None };
    Some((value, closed))
}
