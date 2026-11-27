//! A pane dragged out of its tab: its own tab, another tab, or out of the window.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_ui::pane_move::{Destination, PaneTab, move_to_tab, take_pane};
use dt_ui::split::{Direction, SplitTree};
use dt_ui::tabs::TabSet;

/// A tab of named panes.
struct Tab(SplitTree<&'static str>);

impl PaneTab<&'static str> for Tab {
    fn tree(&self) -> &SplitTree<&'static str> {
        &self.0
    }
    fn tree_mut(&mut self) -> &mut SplitTree<&'static str> {
        &mut self.0
    }
}

/// Tab 1 holds a | b, tab 2 holds c. Tab 1 is active.
fn two_tabs() -> TabSet<Tab> {
    let mut tabs = TabSet::new();
    let mut first = SplitTree::new("a");
    first.split(1, Direction::Right, "b").unwrap();
    let second = tabs.add(Tab(SplitTree::new("c")));
    let first = tabs.add(Tab(first));
    assert_eq!((first, second), (2, 1));
    tabs
}

fn names(tabs: &TabSet<Tab>, id: u64) -> Vec<&'static str> {
    let tree = &tabs.get(id).unwrap().0;
    tree.ids()
        .into_iter()
        .map(|pane| *tree.get(pane).unwrap())
        .collect()
}

#[test]
fn a_drop_on_the_empty_tab_bar_makes_the_pane_its_own_tab() {
    let mut tabs = two_tabs();
    let moved = move_to_tab(&mut tabs, 2, 2, Destination::NewTab, Tab).unwrap();
    assert!(moved.closed.is_none());
    assert_eq!(names(&tabs, moved.tab), ["b"]);
    assert_eq!(names(&tabs, 2), ["a"]);
    assert_eq!(tabs.len(), 3);
    // The new tab is the last one and the shown one.
    assert_eq!(tabs.iter().last().map(|(id, _)| id), Some(moved.tab));
    assert_eq!(tabs.active_id(), Some(moved.tab));
}

#[test]
fn the_only_pane_of_a_tab_is_its_own_tab_already() {
    let mut tabs = two_tabs();
    assert!(move_to_tab(&mut tabs, 1, 1, Destination::NewTab, Tab).is_none());
    assert_eq!(tabs.len(), 2);
}

#[test]
fn a_drop_on_another_tab_docks_the_pane_right_of_its_focused_pane() {
    let mut tabs = two_tabs();
    let moved = move_to_tab(&mut tabs, 2, 1, Destination::Tab(1), Tab).unwrap();
    assert_eq!(moved.tab, 1);
    assert!(moved.closed.is_none());
    assert_eq!(names(&tabs, 1), ["c", "a"]);
    assert_eq!(names(&tabs, 2), ["b"]);
    // Side by side, half each, the moved pane focused, its tab shown.
    let target = &tabs.get(1).unwrap().0;
    let layout = target.layout();
    assert!((layout[0].1.w - 0.5).abs() < 1e-6 && (layout[1].1.x - 0.5).abs() < 1e-6);
    assert_eq!(target.get(target.focused().unwrap()), Some(&"a"));
    assert_eq!(tabs.active_id(), Some(1));
}

#[test]
fn the_last_pane_moved_away_closes_its_tab() {
    let mut tabs = two_tabs();
    let moved = move_to_tab(&mut tabs, 1, 1, Destination::Tab(2), Tab).unwrap();
    assert!(moved.closed.is_some_and(|tab| tab.0.is_empty()));
    assert!(tabs.get(1).is_none());
    assert_eq!(tabs.len(), 1);
    assert_eq!(names(&tabs, 2), ["a", "b", "c"]);
}

#[test]
fn a_drop_on_its_own_tab_or_a_missing_one_changes_nothing() {
    let mut tabs = two_tabs();
    assert!(move_to_tab(&mut tabs, 2, 1, Destination::Tab(2), Tab).is_none());
    assert!(move_to_tab(&mut tabs, 2, 1, Destination::Tab(9), Tab).is_none());
    assert!(move_to_tab(&mut tabs, 2, 7, Destination::Tab(1), Tab).is_none());
    assert_eq!(names(&tabs, 2), ["a", "b"]);
    assert_eq!(names(&tabs, 1), ["c"]);
}

#[test]
fn a_pane_taken_out_for_a_new_window_leaves_its_tab() {
    let mut tabs = two_tabs();
    let (pane, closed) = take_pane(&mut tabs, 2, 1).unwrap();
    assert_eq!(pane, "a");
    assert!(closed.is_none());
    assert_eq!(names(&tabs, 2), ["b"]);
    // The last pane of a tab takes its tab with it; the last tab of the window may go too, and
    // the window's own rule (close it, or open a new tab) decides what follows.
    let (pane, closed) = take_pane(&mut tabs, 1, 1).unwrap();
    assert_eq!(pane, "c");
    assert!(closed.is_some());
    let (_, closed) = take_pane(&mut tabs, 2, 2).unwrap();
    assert!(closed.is_some());
    assert!(tabs.is_empty());
    assert!(take_pane(&mut tabs, 2, 2).is_none());
}
