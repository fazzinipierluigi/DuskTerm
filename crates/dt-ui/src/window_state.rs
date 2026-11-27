//! The window's last size and state, saved on close and used at the next start.
//!
//! It is stored as the `[window]` table of the session file (`session.toml`, whose `version`
//! covers it), not in the configuration the user edits. Sizes and positions are logical pixels.
//! The position is optional: Wayland does not let a client place its window, so it is saved
//! only where the platform reports and honors it.

use crate::session::SESSION_VERSION;
use serde::{Deserialize, Deserializer, Serialize};
use std::path::Path;

/// Largest width or height accepted from the file, in logical pixels.
const MAX_SIDE: f32 = 32_768.0;

/// A rectangle in logical pixels: a display's area or a window's bounds.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
}

impl Rect {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x < self.x + self.width && y >= self.y && y < self.y + self.height
    }
}

/// What is saved: the windowed size (the restore size while maximized or fullscreen), the
/// windowed position where known, and the state.
#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Serialize)]
pub struct WindowState {
    pub width: f32,
    pub height: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub x: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub y: Option<f32>,
    #[serde(default)]
    pub maximized: bool,
    #[serde(default)]
    pub fullscreen: bool,
}

/// Where and how the window opens.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    /// The windowed bounds. The origin is meaningful only when `positioned`.
    pub rect: Rect,
    /// The saved position is used; otherwise the platform or the caller centers the window.
    pub positioned: bool,
    pub maximized: bool,
    pub fullscreen: bool,
}

impl WindowState {
    /// Finite sizes within limits and a finite position, or none.
    #[must_use]
    pub fn is_valid(&self) -> bool {
        let side = |value: f32| (1.0..=MAX_SIDE).contains(&value);
        let coordinate = |value: Option<f32>| value.is_none_or(f32::is_finite);
        side(self.width)
            && side(self.height)
            && coordinate(self.x)
            && coordinate(self.y)
            && self.x.is_some() == self.y.is_some()
    }

    /// Reads the window table of a session file. A missing file or table, a newer session
    /// version or invalid values give `None`, and the caller uses its default.
    #[must_use]
    pub fn load(path: &Path) -> Option<Self> {
        #[derive(Deserialize)]
        struct Only {
            version: u32,
            #[serde(default, deserialize_with = "lenient")]
            window: Option<WindowState>,
        }
        let text = std::fs::read_to_string(path).ok()?;
        let only = toml::from_str::<Only>(&text).ok()?;
        (only.version <= SESSION_VERSION).then_some(only.window)?
    }

    /// Fits the saved window to the displays there are now: on the display that holds its
    /// center or, failing that, its top left corner (else unpositioned, for the platform to place), never larger than that display
    /// nor smaller than `min`, and moved back inside it when it hangs over an edge.
    ///
    /// `displays` lists the displays' areas, the primary first. No display work area is known
    /// to GPUI, so this is the display's full area.
    #[must_use]
    pub fn place(&self, displays: &[Rect], min: (f32, f32)) -> Placement {
        let saved = self.x.zip(self.y);
        let home = saved.and_then(|(x, y)| {
            let (cx, cy) = (x + self.width / 2.0, y + self.height / 2.0);
            displays
                .iter()
                .find(|display| display.contains(cx, cy))
                .or_else(|| displays.iter().find(|display| display.contains(x, y)))
        });
        let area = home.or_else(|| displays.first());
        let fit = |side: f32, room: Option<f32>, least: f32| {
            room.map_or(side, |room| side.min(room)).max(least)
        };
        let width = fit(self.width, area.map(|area| area.width), min.0);
        let height = fit(self.height, area.map(|area| area.height), min.1);
        let (x, y, positioned) = match (saved, home) {
            (Some((x, y)), Some(home)) => (
                x.min(home.x + home.width - width).max(home.x),
                y.min(home.y + home.height - height).max(home.y),
                true,
            ),
            _ => (0.0, 0.0, false),
        };
        Placement {
            rect: Rect {
                x,
                y,
                width,
                height,
            },
            positioned,
            maximized: self.maximized,
            fullscreen: self.fullscreen,
        }
    }
}

/// Reads an optional window table, turning anything malformed or invalid into `None`, so a bad
/// window table never costs the stored tabs.
pub(crate) fn lenient<'de, D: Deserializer<'de>>(
    deserializer: D,
) -> Result<Option<WindowState>, D::Error> {
    let value = toml::Value::deserialize(deserializer)?;
    Ok(value
        .try_into::<WindowState>()
        .ok()
        .filter(WindowState::is_valid))
}

/// The window's state as the platform reports it.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Mode {
    Windowed,
    Maximized,
    Fullscreen,
}

/// Windowed bounds kept, newest last, to step back over the reports of a maximize in progress.
const HISTORY: usize = 6;
/// How close a side must be to the maximized one to count as maximized in that direction (a
/// frame's title bar or border apart).
const SIDE_MARGIN: f32 = 32.0;

/// Follows the window's bounds while it is open, so the restore size is known when it closes.
#[derive(Clone, Copy, Debug, Default)]
pub struct WindowTracker {
    /// The last windowed bounds, oldest first, the unused slots at the end.
    history: [Option<Rect>; HISTORY],
    /// Bounds reported with the maximized or fullscreen state.
    zoomed: Option<Rect>,
    mode: Option<Mode>,
}

impl WindowTracker {
    fn last(&self) -> Option<Rect> {
        self.history.iter().rev().find_map(|rect| *rect)
    }

    fn pop(&mut self) {
        if let Some(slot) = self.history.iter_mut().rev().find(|rect| rect.is_some()) {
            *slot = None;
        }
    }

    /// Records one report of the window's bounds.
    pub fn observe(&mut self, mode: Mode, rect: Rect) {
        if mode == Mode::Windowed {
            if self.last() != Some(rect) {
                if self.history[HISTORY - 1].is_some() {
                    self.history.rotate_left(1);
                    self.history[HISTORY - 1] = None;
                }
                if let Some(slot) = self.history.iter_mut().find(|rect| rect.is_none()) {
                    *slot = Some(rect);
                }
            }
        } else {
            // On the way to maximized, X11 can report the maximized size as windowed just before
            // the state changes, and a window manager that maximizes one direction at a time
            // reports a window as tall (or as wide) as the maximized one in between. Neither is
            // the size to restore: step back over them, keeping at least one.
            if self.mode == Some(Mode::Windowed) {
                let near = |a: f32, b: f32| (a - b).abs() <= SIDE_MARGIN;
                while let Some(last) = self.last()
                    && (near(last.width, rect.width) || near(last.height, rect.height))
                    && self.history.iter().flatten().count() > 1
                {
                    self.pop();
                }
            }
            self.zoomed = Some(rect);
        }
        self.mode = Some(mode);
    }

    /// What to save, with the position only when `keep_position`. `None` before any report.
    #[must_use]
    pub fn state(&self, keep_position: bool) -> Option<WindowState> {
        let mode = self.mode?;
        let last = self.last();
        let rect = last.or(self.zoomed)?;
        let positioned = keep_position && last.is_some();
        let state = WindowState {
            width: rect.width,
            height: rect.height,
            x: positioned.then_some(rect.x),
            y: positioned.then_some(rect.y),
            maximized: mode == Mode::Maximized,
            fullscreen: mode == Mode::Fullscreen,
        };
        state.is_valid().then_some(state)
    }
}
