//! The window's size and state, kept in the session file across restarts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use dt_ui::session::SessionSnapshot;
use dt_ui::window_state::{Mode, Rect, WindowState, WindowTracker};
use std::fs;
use std::path::PathBuf;
use std::sync::atomic::{AtomicUsize, Ordering};

static NEXT: AtomicUsize = AtomicUsize::new(0);
const MIN: (f32, f32) = (480.0, 300.0);

fn file() -> PathBuf {
    let n = NEXT.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("dt-window-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    dir.join("session.toml")
}

const fn rect(x: f32, y: f32, width: f32, height: f32) -> Rect {
    Rect {
        x,
        y,
        width,
        height,
    }
}

const fn state(width: f32, height: f32, position: Option<(f32, f32)>) -> WindowState {
    WindowState {
        width,
        height,
        x: match position {
            Some((x, _)) => Some(x),
            None => None,
        },
        y: match position {
            Some((_, y)) => Some(y),
            None => None,
        },
        maximized: false,
        fullscreen: false,
    }
}

#[test]
fn saved_with_the_session_and_loaded_back() {
    let path = file();
    let mut saved = state(1000.0, 640.0, Some((40.0, 30.0)));
    saved.maximized = true;
    let snapshot = SessionSnapshot {
        window: Some(saved),
        ..SessionSnapshot::default()
    };
    snapshot.save(&path).unwrap();
    assert_eq!(SessionSnapshot::load(&path).window, Some(saved));
    assert_eq!(WindowState::load(&path), Some(saved));
    let text = fs::read_to_string(&path).unwrap();
    assert!(text.contains("[window]"), "{text}");
}

#[test]
fn missing_file_or_table_gives_nothing() {
    let path = file();
    assert_eq!(WindowState::load(&path), None);
    fs::write(&path, "version = 1\nactive = 0\n").unwrap();
    assert_eq!(WindowState::load(&path), None);
}

#[test]
fn invalid_window_is_dropped_but_the_tabs_stay() {
    let path = file();
    fs::write(
        &path,
        "version = 1\nactive = 0\n[window]\nwidth = \"wide\"\nheight = 600\n\n[[tabs]]\nfocused = 0\n[tabs.layout]\nkind = \"pane\"\n[tabs.layout.pane]\n",
    )
    .unwrap();
    assert_eq!(WindowState::load(&path), None);
    let snapshot = SessionSnapshot::load(&path);
    assert_eq!(snapshot.window, None);
    assert_eq!(snapshot.tabs.len(), 1);
    for bad in [
        "width = -5.0\nheight = 600.0",
        "width = 0.0\nheight = 600.0",
        "width = 800.0\nheight = nan",
        "width = 800.0\nheight = inf",
        "width = 1e9\nheight = 600.0",
        "width = 800.0\nheight = 600.0\nx = nan\ny = 0.0",
    ] {
        fs::write(&path, format!("version = 1\n[window]\n{bad}\n")).unwrap();
        assert_eq!(WindowState::load(&path), None, "{bad}");
    }
}

#[test]
fn newer_session_version_is_ignored() {
    let path = file();
    fs::write(
        &path,
        "version = 99\n[window]\nwidth = 800.0\nheight = 600.0\n",
    )
    .unwrap();
    assert_eq!(WindowState::load(&path), None);
}

#[test]
fn fits_the_display_it_was_on() {
    let displays = [rect(0.0, 0.0, 1920.0, 1080.0)];
    let placed = state(1000.0, 700.0, Some((100.0, 50.0))).place(&displays, MIN);
    assert_eq!(placed.rect, rect(100.0, 50.0, 1000.0, 700.0));
    assert!(placed.positioned);
}

#[test]
fn too_large_for_a_smaller_monitor_is_clamped() {
    // Saved on a 2560x1440 monitor, opened on a 1366x768 one.
    let displays = [rect(0.0, 0.0, 1366.0, 768.0)];
    let placed = state(2400.0, 1300.0, Some((80.0, 60.0))).place(&displays, MIN);
    assert_eq!(placed.rect, rect(0.0, 0.0, 1366.0, 768.0));
}

#[test]
fn moved_back_inside_when_hanging_over_the_edge() {
    let displays = [rect(0.0, 0.0, 1920.0, 1080.0)];
    let placed = state(800.0, 600.0, Some((1500.0, 900.0))).place(&displays, MIN);
    assert_eq!(placed.rect, rect(1120.0, 480.0, 800.0, 600.0));
}

#[test]
fn second_monitor_keeps_its_place() {
    let displays = [
        rect(0.0, 0.0, 1920.0, 1080.0),
        rect(1920.0, 0.0, 1280.0, 1024.0),
    ];
    let placed = state(1000.0, 800.0, Some((2000.0, 100.0))).place(&displays, MIN);
    assert_eq!(placed.rect, rect(2000.0, 100.0, 1000.0, 800.0));
}

#[test]
fn monitor_gone_centers_on_the_first_display() {
    let displays = [rect(0.0, 0.0, 1920.0, 1080.0)];
    let placed = state(1000.0, 800.0, Some((2400.0, 100.0))).place(&displays, MIN);
    assert!(!placed.positioned);
    assert_eq!(placed.rect.width, 1000.0);
    assert_eq!(placed.rect.height, 800.0);
}

#[test]
fn no_position_is_left_to_the_platform() {
    let displays = [rect(0.0, 0.0, 1280.0, 720.0)];
    let placed = state(1600.0, 500.0, None).place(&displays, MIN);
    assert!(!placed.positioned);
    assert_eq!(placed.rect.width, 1280.0);
    assert_eq!(placed.rect.height, 500.0);
}

#[test]
fn never_below_the_minimum() {
    let placed = state(500.0, 320.0, None).place(&[rect(0.0, 0.0, 400.0, 250.0)], MIN);
    assert_eq!((placed.rect.width, placed.rect.height), MIN);
    let placed = state(200.0, 100.0, None).place(&[], MIN);
    assert_eq!((placed.rect.width, placed.rect.height), MIN);
}

#[test]
fn maximized_and_fullscreen_are_kept() {
    let mut saved = state(900.0, 600.0, None);
    saved.maximized = true;
    let placed = saved.place(&[rect(0.0, 0.0, 1920.0, 1080.0)], MIN);
    assert!(placed.maximized && !placed.fullscreen);
    saved.fullscreen = true;
    assert!(saved.place(&[], MIN).fullscreen);
}

#[test]
fn tracker_keeps_the_restore_size_while_maximized() {
    let mut tracker = WindowTracker::default();
    assert_eq!(tracker.state(true), None);
    tracker.observe(Mode::Windowed, rect(10.0, 20.0, 900.0, 600.0));
    // X11 may report the maximized size before the maximized state.
    tracker.observe(Mode::Windowed, rect(0.0, 0.0, 1920.0, 1080.0));
    tracker.observe(Mode::Maximized, rect(0.0, 0.0, 1920.0, 1080.0));
    let saved = tracker.state(true).unwrap();
    assert_eq!(
        saved,
        WindowState {
            width: 900.0,
            height: 600.0,
            x: Some(10.0),
            y: Some(20.0),
            maximized: true,
            fullscreen: false,
        }
    );
    tracker.observe(Mode::Windowed, rect(10.0, 20.0, 900.0, 600.0));
    assert!(!tracker.state(true).unwrap().maximized);
}

#[test]
fn tracker_uses_the_maximized_bounds_when_nothing_else_is_known() {
    // Wayland reports the restore bounds with the maximized state.
    let mut tracker = WindowTracker::default();
    tracker.observe(Mode::Maximized, rect(0.0, 0.0, 1100.0, 700.0));
    let saved = tracker.state(false).unwrap();
    assert_eq!(
        (saved.width, saved.height, saved.x, saved.y),
        (1100.0, 700.0, None, None)
    );
    assert!(saved.maximized);
}

#[test]
fn tracker_fullscreen() {
    let mut tracker = WindowTracker::default();
    tracker.observe(Mode::Windowed, rect(5.0, 5.0, 800.0, 500.0));
    tracker.observe(Mode::Fullscreen, rect(0.0, 0.0, 1920.0, 1080.0));
    let saved = tracker.state(true).unwrap();
    assert!(saved.fullscreen);
    assert_eq!((saved.width, saved.height), (800.0, 500.0));
}

#[test]
fn tracker_skips_half_maximized_steps() {
    // A window manager that maximizes one direction at a time reports a windowed window as
    // tall as the screen (or as wide) in between.
    let mut tracker = WindowTracker::default();
    tracker.observe(Mode::Windowed, rect(120.0, 90.0, 900.0, 600.0));
    tracker.observe(Mode::Windowed, rect(120.0, 20.0, 900.0, 975.0));
    tracker.observe(Mode::Windowed, rect(121.0, 20.0, 900.0, 975.0));
    tracker.observe(Mode::Maximized, rect(0.0, 0.0, 1600.0, 981.0));
    let saved = tracker.state(true).unwrap();
    assert_eq!(
        (saved.width, saved.height, saved.x, saved.y),
        (900.0, 600.0, Some(120.0), Some(90.0))
    );
    // Restored the same way: the half steps on the way back are not the restore size either.
    tracker.observe(Mode::Windowed, rect(0.0, 80.0, 1600.0, 600.0));
    tracker.observe(Mode::Windowed, rect(120.0, 90.0, 900.0, 600.0));
    assert_eq!(tracker.state(true).unwrap().width, 900.0);
}
