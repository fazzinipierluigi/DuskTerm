//! The window's size and state, kept in the session file across restarts.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::float_cmp)]

use dt_ui::session::SessionSnapshot;
use dt_ui::window_state::{
    CASCADE_STEP, Mode, Rect, Screen, WindowState, WindowTracker, claim_instance_slot,
};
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

/// A display without panels or docks: its work area is all of it.
const fn full(x: f32, y: f32, width: f32, height: f32) -> Screen {
    Screen::full(rect(x, y, width, height))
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
    let displays = [full(0.0, 0.0, 1920.0, 1080.0)];
    let placed = state(1000.0, 700.0, Some((100.0, 50.0))).place(&displays, MIN, 0);
    assert_eq!(placed.rect, rect(100.0, 50.0, 1000.0, 700.0));
    assert!(placed.positioned);
}

#[test]
fn too_large_for_a_smaller_monitor_is_clamped() {
    // Saved on a 2560x1440 monitor, opened on a 1366x768 one.
    let displays = [full(0.0, 0.0, 1366.0, 768.0)];
    let placed = state(2400.0, 1300.0, Some((80.0, 60.0))).place(&displays, MIN, 0);
    assert_eq!(placed.rect, rect(0.0, 0.0, 1366.0, 768.0));
}

#[test]
fn moved_back_inside_when_hanging_over_the_edge() {
    let displays = [full(0.0, 0.0, 1920.0, 1080.0)];
    let placed = state(800.0, 600.0, Some((1500.0, 900.0))).place(&displays, MIN, 0);
    assert_eq!(placed.rect, rect(1120.0, 480.0, 800.0, 600.0));
}

#[test]
fn second_monitor_keeps_its_place() {
    let displays = [
        full(0.0, 0.0, 1920.0, 1080.0),
        full(1920.0, 0.0, 1280.0, 1024.0),
    ];
    let placed = state(1000.0, 800.0, Some((2000.0, 100.0))).place(&displays, MIN, 0);
    assert_eq!(placed.rect, rect(2000.0, 100.0, 1000.0, 800.0));
}

#[test]
fn monitor_gone_centers_on_the_first_display() {
    let displays = [full(0.0, 0.0, 1920.0, 1080.0)];
    let placed = state(1000.0, 800.0, Some((2400.0, 100.0))).place(&displays, MIN, 0);
    assert!(!placed.positioned);
    assert_eq!(placed.rect.width, 1000.0);
    assert_eq!(placed.rect.height, 800.0);
}

#[test]
fn no_position_is_left_to_the_platform() {
    let displays = [full(0.0, 0.0, 1280.0, 720.0)];
    let placed = state(1600.0, 500.0, None).place(&displays, MIN, 0);
    assert!(!placed.positioned);
    assert_eq!(placed.rect.width, 1280.0);
    assert_eq!(placed.rect.height, 500.0);
}

#[test]
fn never_below_the_minimum() {
    let placed = state(500.0, 320.0, None).place(&[full(0.0, 0.0, 400.0, 250.0)], MIN, 0);
    assert_eq!((placed.rect.width, placed.rect.height), MIN);
    let placed = state(200.0, 100.0, None).place(&[], MIN, 0);
    assert_eq!((placed.rect.width, placed.rect.height), MIN);
}

#[test]
fn maximized_and_fullscreen_are_kept() {
    let mut saved = state(900.0, 600.0, None);
    saved.maximized = true;
    let placed = saved.place(&[full(0.0, 0.0, 1920.0, 1080.0)], MIN, 0);
    assert!(placed.maximized && !placed.fullscreen);
    saved.fullscreen = true;
    assert!(saved.place(&[], MIN, 0).fullscreen);
}

/// A 1920x1080 display with a 27 px top panel and a 48 px dock at the bottom.
const PANELS: Screen = Screen {
    bounds: rect(0.0, 0.0, 1920.0, 1080.0),
    work_area: rect(0.0, 27.0, 1920.0, 1005.0),
};

#[test]
fn restored_window_fits_the_work_area() {
    // As tall as the display: it would hide under the panel and the dock.
    let placed = state(1200.0, 1080.0, Some((100.0, 0.0))).place(&[PANELS], MIN, 0);
    assert_eq!(placed.rect, rect(100.0, 27.0, 1200.0, 1005.0));
    // Saved behind the dock: moved up above it, size kept.
    let placed = state(800.0, 600.0, Some((300.0, 700.0))).place(&[PANELS], MIN, 0);
    assert_eq!(placed.rect, rect(300.0, 432.0, 800.0, 600.0));
    // Larger than the display on both sides: the work area exactly.
    let placed = state(2400.0, 1300.0, Some((0.0, 0.0))).place(&[PANELS], MIN, 0);
    assert_eq!(placed.rect, PANELS.work_area);
}

#[test]
fn the_display_is_found_by_its_full_area() {
    // The center is on the second display's dock: still that display, inside its work area.
    let second = Screen {
        bounds: rect(1920.0, 0.0, 1280.0, 1024.0),
        work_area: rect(1920.0, 0.0, 1280.0, 980.0),
    };
    let placed = state(1000.0, 300.0, Some((2000.0, 860.0))).place(&[PANELS, second], MIN, 0);
    assert!(placed.positioned);
    assert_eq!(placed.rect, rect(2000.0, 680.0, 1000.0, 300.0));
}

#[test]
fn unpositioned_window_is_centered_in_the_work_area() {
    let placed = state(1000.0, 600.0, None).place(&[PANELS], MIN, 0);
    assert!(!placed.positioned);
    assert_eq!(placed.rect, rect(460.0, 229.5, 1000.0, 600.0));
}

#[test]
fn a_second_instance_opens_cascaded() {
    let saved = state(900.0, 600.0, Some((120.0, 90.0)));
    let first = saved.place(&[PANELS], MIN, 0);
    let second = saved.place(&[PANELS], MIN, 1);
    let third = saved.place(&[PANELS], MIN, 2);
    assert_eq!(first.rect, rect(120.0, 90.0, 900.0, 600.0));
    assert!(second.positioned);
    let step = CASCADE_STEP;
    assert_eq!(second.rect, rect(120.0 + step, 90.0 + step, 900.0, 600.0));
    let (x, y) = (120.0 + 2.0 * step, 90.0 + 2.0 * step);
    assert_eq!(third.rect, rect(x, y, 900.0, 600.0));
    // Without a saved position (a first start, Wayland's file) it cascades from the center.
    let centered = state(1000.0, 600.0, None).place(&[PANELS], MIN, 1);
    assert!(centered.positioned);
    assert_eq!(
        centered.rect,
        rect(460.0 + step, 229.5 + step, 1000.0, 600.0)
    );
}

#[test]
fn a_cascade_with_no_room_below_goes_the_other_way() {
    // At the work area's bottom right corner: the offset goes up and left instead.
    let saved = state(800.0, 500.0, Some((1120.0, 532.0)));
    let second = saved.place(&[PANELS], MIN, 1);
    let step = CASCADE_STEP;
    assert_eq!(second.rect, rect(1120.0 - step, 532.0 - step, 800.0, 500.0));
    // As large as the work area: no room either way, it stays inside it.
    let saved = state(1920.0, 1005.0, Some((0.0, 27.0)));
    assert_eq!(saved.place(&[PANELS], MIN, 1).rect, PANELS.work_area);
    // No display known: nothing to cascade in, the platform places it.
    assert!(!saved.place(&[], MIN, 1).positioned);
}

fn lock_dir(name: &str) -> PathBuf {
    let dir = file().parent().unwrap().join(name);
    fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn the_first_instance_gets_slot_zero() {
    let dir = lock_dir("alone");
    let (slot, held) = claim_instance_slot(&dir);
    assert_eq!(slot, 0);
    assert!(
        held.is_none(),
        "the session lock is the workspace's to take"
    );
}

#[test]
fn later_instances_get_the_next_free_slot() {
    let dir = lock_dir("many");
    // The first instance's workspace holds the session lock.
    let session = fs::File::create(dir.join("session.lock")).unwrap();
    session.try_lock().unwrap();
    let (second, second_lock) = claim_instance_slot(&dir);
    let (third, third_lock) = claim_instance_slot(&dir);
    assert_eq!((second, third), (1, 2));
    assert!(second_lock.is_some() && third_lock.is_some());
    // The second closes: the next one takes its slot again.
    drop(second_lock);
    assert_eq!(claim_instance_slot(&dir).0, 1);
    drop((session, third_lock));
    assert_eq!(claim_instance_slot(&dir).0, 0);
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
