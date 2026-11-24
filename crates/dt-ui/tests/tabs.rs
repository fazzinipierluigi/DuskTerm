//! Tab set behavior.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_ui::tabs::{ClosedTabs, TabSet};

fn order(tabs: &TabSet<&'static str>) -> Vec<&'static str> {
    tabs.iter().map(|(_, value)| *value).collect()
}

#[test]
fn tabs_reorder_cycle_and_mru() {
    let mut tabs = TabSet::new();
    let a = tabs.add("a");
    let b = tabs.add("b");
    let c = tabs.add("c");
    assert_eq!(tabs.active_id(), Some(c));
    tabs.next(true);
    assert_eq!(tabs.active_id(), Some(a));
    tabs.previous(true);
    assert_eq!(tabs.active_id(), Some(c));
    tabs.next(false);
    assert_eq!(tabs.active_id(), Some(c));
    tabs.activate(a);
    tabs.move_active(1);
    assert_eq!(order(&tabs), ["b", "a", "c"]);
    assert_eq!(tabs.active_id(), Some(a));
    tabs.move_active(-5);
    assert_eq!(order(&tabs), ["a", "b", "c"]);
    tabs.move_to(c, 0);
    assert_eq!(order(&tabs), ["c", "a", "b"]);
    tabs.activate(b);
    tabs.toggle_last();
    assert_eq!(tabs.active_id(), Some(a));
    assert!(tabs.activate_index(0));
    assert_eq!(tabs.active_id(), Some(c));
    assert!(!tabs.activate_index(9));
}

#[test]
fn closing_active_returns_to_most_recent() {
    let mut tabs = TabSet::new();
    let a = tabs.add("a");
    let b = tabs.add("b");
    let c = tabs.add("c");
    tabs.activate(a);
    tabs.activate(c);
    assert_eq!(tabs.close(c), Some("c"));
    assert_eq!(tabs.active_id(), Some(a));
    assert_eq!(tabs.close(b), Some("b"));
    assert_eq!(tabs.active_id(), Some(a));
    assert_eq!(tabs.close(a), Some("a"));
    assert_eq!(tabs.active_id(), None);
    assert!(tabs.is_empty());
}

#[test]
fn reopen_closed() {
    let mut closed = ClosedTabs::with_capacity(2);
    closed.push(1);
    closed.push(2);
    closed.push(3);
    assert_eq!(closed.pop(), Some(3));
    assert_eq!(closed.pop(), Some(2));
    assert_eq!(closed.pop(), None);
}
