//! Notifications for terminals the user is not looking at.

use std::time::{Duration, Instant};

const QUIET_BEFORE_ACTIVITY: Duration = Duration::from_secs(30);

/// A desktop notification to show.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct Notification {
    pub title: String,
    pub body: String,
}

/// Decides when background work deserves a notification.
#[derive(Clone, Debug)]
pub struct ActivityTracker {
    min_command: Duration,
    focused: bool,
    last_output: Option<Instant>,
    activity_notified: bool,
}

impl ActivityTracker {
    /// Commands shorter than `min_command` never notify.
    #[must_use]
    pub const fn new(min_command: Duration) -> Self {
        Self {
            min_command,
            focused: true,
            last_output: None,
            activity_notified: false,
        }
    }

    /// Records a focus change.
    pub const fn on_focus(&mut self, focused: bool) -> Option<Notification> {
        self.focused = focused;
        if focused {
            self.activity_notified = false;
        }
        None
    }

    /// Records output. Notifies once when an unfocused terminal wakes after a quiet period.
    pub fn on_output(&mut self, now: Instant) -> Option<Notification> {
        let quiet = self
            .last_output
            .is_some_and(|last| now.saturating_duration_since(last) >= QUIET_BEFORE_ACTIVITY);
        self.last_output = Some(now);
        if self.focused || self.activity_notified || !quiet {
            return None;
        }
        self.activity_notified = true;
        Some(Notification {
            title: "DuskTerm".to_owned(),
            body: "New activity in the terminal".to_owned(),
        })
    }

    /// Notifies when a long command ends while the window is unfocused.
    pub fn on_command_end(
        &mut self,
        exit: Option<i32>,
        duration: Option<Duration>,
    ) -> Option<Notification> {
        if self.focused || duration.is_none_or(|duration| duration < self.min_command) {
            return None;
        }
        let body = match exit {
            Some(0) | None => "Command finished".to_owned(),
            Some(code) => format!("Command failed with exit code {code}"),
        };
        Some(Notification {
            title: "DuskTerm".to_owned(),
            body,
        })
    }
}
