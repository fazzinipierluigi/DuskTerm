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

/// A display: its whole area and its work area, the part panels, docks and the taskbar leave
/// free (X11 `_NET_WORKAREA`, Windows' monitor work area, macOS `visibleFrame`).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Screen {
    pub bounds: Rect,
    pub work_area: Rect,
}

impl Screen {
    /// A display whose work area is all of it (none reported, as on Wayland).
    #[must_use]
    pub const fn full(bounds: Rect) -> Self {
        Self {
            bounds,
            work_area: bounds,
        }
    }
}

/// How far each further instance's window is moved right and down from the first one's, in
/// logical pixels: about a title bar, as window managers cascade.
pub const CASCADE_STEP: f32 = 32.0;

/// Instance slots tried after the first; more instances than this share the last offset.
const MAX_SLOTS: usize = 32;

/// Which of this user's running instances this one is, for [`WindowState::place`]'s cascade.
///
/// Slot 0 when no other instance holds the session lock (`session.lock` in `dir`, which the
/// workspace takes next): nothing is held then. Otherwise the first `window-<n>.lock` this
/// process can lock, returned so the caller holds it while it runs; the slot is free again when
/// the process ends, whatever way it ends. Without a writable `dir` it is slot 0.
#[must_use]
pub fn claim_instance_slot(dir: &Path) -> (usize, Option<std::fs::File>) {
    let open = |name: &str| {
        std::fs::File::options()
            .create(true)
            .write(true)
            .truncate(false)
            .open(dir.join(name))
            .ok()
    };
    let Some(session) = open("session.lock") else {
        return (0, None);
    };
    if session.try_lock().is_ok() {
        return (0, None);
    }
    for slot in 1..=MAX_SLOTS {
        if let Some(file) = open(&format!("window-{slot}.lock"))
            && file.try_lock().is_ok()
        {
            return (slot, Some(file));
        }
    }
    (MAX_SLOTS, None)
}

/// `start` moved by `offset` along one side of `area` (`area_start`, `area_len`) for a window
/// side of `len`: forward when it fits, else backward, and always inside the area.
fn cascade(start: f32, offset: f32, len: f32, area_start: f32, area_len: f32) -> f32 {
    let end = area_start + area_len - len;
    let moved = if start + offset <= end {
        start + offset
    } else {
        start - offset
    };
    moved.min(end).max(area_start)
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
    /// The windowed bounds. The origin is the saved position (or its cascade) when
    /// `positioned`; otherwise the window centered in the work area, or zero with no display.
    pub rect: Rect,
    /// The origin is a place to keep: the saved position, or a cascade from it or from the
    /// center. Otherwise the window may as well be centered by the platform.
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

    /// Fits the saved window to the displays there are now: on the display whose whole area
    /// holds its center or, failing that, its top left corner (else on the first display,
    /// centered), never larger than that display's work area nor smaller than `min`, and moved
    /// back inside the work area when it hangs over its edge or under a panel.
    ///
    /// `screens` lists the displays, the primary first. `slot` is this instance's
    /// ([`claim_instance_slot`]): a further instance opens [`CASCADE_STEP`] right and down per
    /// slot from where the first one opens (up and left where there is no room), so it is not
    /// exactly on top of it.
    #[must_use]
    pub fn place(&self, screens: &[Screen], min: (f32, f32), slot: usize) -> Placement {
        let saved = self.x.zip(self.y);
        let home = saved.and_then(|(x, y)| {
            let (cx, cy) = (x + self.width / 2.0, y + self.height / 2.0);
            screens
                .iter()
                .find(|screen| screen.bounds.contains(cx, cy))
                .or_else(|| screens.iter().find(|screen| screen.bounds.contains(x, y)))
        });
        let area = home
            .or_else(|| screens.first())
            .map(|screen| screen.work_area);
        let fit = |side: f32, room: Option<f32>, least: f32| {
            room.map_or(side, |room| side.min(room)).max(least)
        };
        let width = fit(self.width, area.map(|area| area.width), min.0);
        let height = fit(self.height, area.map(|area| area.height), min.1);
        let (mut x, mut y, mut positioned) = match (saved, home.map(|home| home.work_area)) {
            (Some((x, y)), Some(home)) => (
                x.min(home.x + home.width - width).max(home.x),
                y.min(home.y + home.height - height).max(home.y),
                true,
            ),
            _ => area.map_or((0.0, 0.0, false), |area| {
                (
                    area.x + (area.width - width) / 2.0,
                    area.y + (area.height - height) / 2.0,
                    false,
                )
            }),
        };
        if slot > 0
            && let Some(area) = area
        {
            #[allow(clippy::cast_precision_loss, reason = "a slot is at most MAX_SLOTS")]
            let offset = CASCADE_STEP * slot as f32;
            x = cascade(x, offset, width, area.x, area.width);
            y = cascade(y, offset, height, area.y, area.height);
            positioned = true;
        }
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
