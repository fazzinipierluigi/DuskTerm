//! Session persistence.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_ui::session::{LayoutNode, PaneState, SessionSnapshot, TabState};
use dt_ui::split::{Axis, Direction, SplitTree};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);

fn file() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dt-session-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("session.toml")
}

fn pane(cwd: &str) -> PaneState {
    PaneState {
        profile: Some("local:bash".to_owned()),
        cwd: Some(cwd.to_owned()),
    }
}

#[test]
fn session_round_trip() {
    let mut tree = SplitTree::new(pane("/a"));
    let first = tree.focused().unwrap();
    let second = tree.split(first, Direction::Right, pane("/b")).unwrap();
    tree.split(second, Direction::Down, pane("/c")).unwrap();
    tree.focus(second);
    let layout = tree.to_layout(Clone::clone).unwrap();
    let snapshot = SessionSnapshot {
        version: 1,
        active: 0,
        window: None,
        tabs: vec![TabState {
            title: Some("work".to_owned()),
            color: None,
            focused: tree.focused_index(),
            layout,
        }],
    };
    let path = file();
    snapshot.save(&path).unwrap();
    let loaded = SessionSnapshot::load(&path);
    assert_eq!(loaded, snapshot);
    let restored =
        SplitTree::from_layout(&loaded.tabs[0].layout, loaded.tabs[0].focused, Clone::clone)
            .unwrap();
    assert_eq!(restored.len(), 3);
    assert_eq!(
        restored
            .get(restored.focused().unwrap())
            .unwrap()
            .cwd
            .as_deref(),
        Some("/b")
    );
}

#[test]
fn corrupt_session_is_empty() {
    let path = file();
    fs::write(&path, "tabs = [not valid").unwrap();
    assert!(SessionSnapshot::load(&path).tabs.is_empty());
    assert!(
        SessionSnapshot::load(&path.with_extension("missing"))
            .tabs
            .is_empty()
    );
}

#[test]
fn invalid_layouts_are_dropped() {
    let empty = LayoutNode::Split {
        axis: Axis::Horizontal,
        ratios: vec![],
        children: vec![],
    };
    let good = LayoutNode::Pane { pane: pane("/ok") };
    let snapshot = SessionSnapshot {
        version: 1,
        active: 9,
        window: None,
        tabs: vec![
            TabState {
                title: None,
                color: None,
                focused: 0,
                layout: empty,
            },
            TabState {
                title: None,
                color: None,
                focused: 7,
                layout: good,
            },
        ],
    };
    let path = file();
    snapshot.save(&path).unwrap();
    let loaded = SessionSnapshot::load(&path);
    assert_eq!(loaded.tabs.len(), 1);
    assert_eq!(loaded.active, 0);
    assert!(
        SplitTree::from_layout(&loaded.tabs[0].layout, loaded.tabs[0].focused, Clone::clone)
            .is_some()
    );
}

#[test]
fn bad_ratios_become_equal() {
    let layout = LayoutNode::Split {
        axis: Axis::Vertical,
        ratios: vec![f32::NAN, -1.0],
        children: vec![
            LayoutNode::Pane { pane: pane("/a") },
            LayoutNode::Pane { pane: pane("/b") },
        ],
    };
    let tree = SplitTree::from_layout(&layout, 0, Clone::clone).unwrap();
    for (_, rect) in tree.layout() {
        assert!((rect.h - 0.5).abs() < 0.001);
    }
}
