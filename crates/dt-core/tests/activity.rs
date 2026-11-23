//! Notifications for background terminals.
#![allow(clippy::expect_used)]

use dt_core::activity::ActivityTracker;
use std::time::{Duration, Instant};

#[test]
fn notifies_when_unfocused_command_ends() {
    let mut tracker = ActivityTracker::new(Duration::from_secs(5));
    assert!(tracker.on_focus(false).is_none());
    let note = tracker
        .on_command_end(Some(2), Some(Duration::from_secs(9)))
        .expect("notification");
    assert!(note.body.contains('2'));
    assert!(
        tracker
            .on_command_end(Some(0), Some(Duration::from_secs(1)))
            .is_none()
    );
}

#[test]
fn no_notification_when_focused() {
    let mut tracker = ActivityTracker::new(Duration::from_secs(5));
    assert!(tracker.on_focus(true).is_none());
    assert!(
        tracker
            .on_command_end(Some(0), Some(Duration::from_secs(60)))
            .is_none()
    );
    assert!(tracker.on_output(Instant::now()).is_none());
}

#[test]
fn output_after_quiet_period_notifies_once() {
    let mut tracker = ActivityTracker::new(Duration::from_secs(5));
    let start = Instant::now();
    assert!(tracker.on_output(start).is_none());
    assert!(tracker.on_focus(false).is_none());
    assert!(tracker.on_output(start + Duration::from_secs(1)).is_none());
    assert!(tracker.on_output(start + Duration::from_secs(40)).is_some());
    assert!(tracker.on_output(start + Duration::from_secs(90)).is_none());
}
