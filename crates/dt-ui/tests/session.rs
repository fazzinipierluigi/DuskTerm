//! Session persistence.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_ui::session::{LayoutNode, PaneState, SessionSnapshot, TabState, TmuxAttach};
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
            tmux: None,
        }],
        windows: Vec::new(),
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
                tmux: None,
            },
            TabState {
                title: None,
                color: None,
                focused: 7,
                layout: good,
                tmux: None,
            },
        ],
        windows: Vec::new(),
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

#[test]
fn control_mode_tabs_keep_their_session_and_host() {
    // A control-mode client is stored as one tab: the session to attach to and, over SSH, the
    // profile of its host. The layout is a plain pane, which is what a build without restore of
    // control tabs opens instead.
    let snapshot = SessionSnapshot {
        version: 1,
        active: 1,
        window: None,
        tabs: vec![
            TabState {
                title: None,
                color: None,
                focused: 0,
                layout: LayoutNode::Pane { pane: pane("/a") },
                tmux: None,
            },
            TabState {
                title: Some("one".to_owned()),
                color: None,
                focused: 0,
                layout: LayoutNode::Pane {
                    pane: PaneState::default(),
                },
                tmux: Some(TmuxAttach {
                    session: "far x'y".to_owned(),
                    host: Some("lab".to_owned()),
                }),
            },
        ],
        windows: Vec::new(),
    };
    let path = file();
    snapshot.save(&path).unwrap();
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.starts_with("version = 1"), "{text}");
    assert_eq!(text.matches("tmux").count(), 1, "{text}");
    assert_eq!(SessionSnapshot::load(&path), snapshot);
}

#[test]
fn session_files_with_or_without_tmux_load() {
    // A file written before control tabs were kept, and one with a field this build does not
    // know (what an older build sees in a file with `tmux`): both load.
    let path = file();
    fs::write(
        &path,
        "version = 1\n[[tabs]]\n[tabs.layout]\nkind = \"pane\"\n[tabs.layout.pane]\ncwd = \"/a\"\n",
    )
    .unwrap();
    let loaded = SessionSnapshot::load(&path);
    assert_eq!(loaded.tabs.len(), 1);
    assert_eq!(loaded.tabs[0].tmux, None);
    fs::write(
        &path,
        "version = 1\n[[tabs]]\n[tabs.later]\nx = 1\n[tabs.layout]\nkind = \"pane\"\n[tabs.layout.pane]\n[tabs.tmux]\nsession = \"ctl\"\n",
    )
    .unwrap();
    let loaded = SessionSnapshot::load(&path);
    assert_eq!(
        loaded.tabs[0].tmux,
        Some(TmuxAttach {
            session: "ctl".to_owned(),
            host: None,
        })
    );
}

#[test]
fn other_windows_keep_their_own_tabs() {
    use dt_ui::session::WindowSession;
    use dt_ui::window_state::WindowState;
    let one = |cwd: &str| LayoutNode::Pane { pane: pane(cwd) };
    let tab = |cwd: &str| TabState {
        title: None,
        color: None,
        focused: 0,
        layout: one(cwd),
        tmux: None,
    };
    let snapshot = SessionSnapshot {
        tabs: vec![tab("/main")],
        windows: vec![WindowSession {
            active: 1,
            window: Some(WindowState {
                width: 640.0,
                height: 400.0,
                x: Some(40.0),
                y: Some(60.0),
                maximized: false,
                fullscreen: false,
            }),
            tabs: vec![tab("/a"), tab("/b")],
        }],
        ..SessionSnapshot::default()
    };
    let path = file();
    snapshot.save(&path).unwrap();
    let loaded = SessionSnapshot::load(&path);
    assert_eq!(loaded, snapshot);
    // A window left with no valid tab is dropped, an active index past its tabs is reset.
    fs::write(
        &path,
        "version = 1\n[[windows]]\nactive = 5\n[[windows.tabs]]\n[windows.tabs.layout]\nkind = \"pane\"\n[windows.tabs.layout.pane]\ncwd = \"/x\"\n[[windows]]\n[[windows.tabs]]\n[windows.tabs.layout]\nkind = \"split\"\naxis = \"horizontal\"\nratios = [1.0]\nchildren = []\n",
    )
    .unwrap();
    let loaded = SessionSnapshot::load(&path);
    assert_eq!(loaded.windows.len(), 1);
    assert_eq!(loaded.windows[0].active, 0);
    assert_eq!(loaded.windows[0].tabs.len(), 1);
    // A file without other windows writes no `windows` key, as before.
    let path = file();
    SessionSnapshot {
        tabs: vec![tab("/main")],
        ..SessionSnapshot::default()
    }
    .save(&path)
    .unwrap();
    assert!(!fs::read_to_string(&path).unwrap().contains("windows"));
}
