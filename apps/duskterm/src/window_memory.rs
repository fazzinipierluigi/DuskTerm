//! The window opens at the size and state it had when it last closed.
//!
//! The state lives in the session file (`dt_ui::window_state`). It is read once before the
//! window opens and written by the workspace when the window closes. A second instance opens
//! cascaded from where the first one opens, not on top of it.

use dt_ui::window_state::{Mode, Rect, Screen, WindowState};
use gpui::{App, Bounds, Pixels, Window, WindowBounds, point, px, size};
use std::path::Path;
use std::sync::OnceLock;

/// This instance's cascade slot lock (`window-<n>.lock`), held until the process ends.
static SLOT_LOCK: OnceLock<std::fs::File> = OnceLock::new();

/// The smallest window, as Tabby's (`minWidth: 400, minHeight: 300` in `app/lib/window.ts`):
/// below it the settings sidebar, dialogs and toolbars have no room left for their labels.
pub(crate) const MIN_SIZE: (f32, f32) = (400.0, 300.0);
/// The size of a first start, or when nothing valid was saved.
const DEFAULT_SIZE: (f32, f32) = (1280.0, 800.0);

fn rect(bounds: Bounds<Pixels>) -> Rect {
    Rect {
        x: f32::from(bounds.origin.x),
        y: f32::from(bounds.origin.y),
        width: f32::from(bounds.size.width),
        height: f32::from(bounds.size.height),
    }
}

/// Wayland does not let a client place its window, so no position is saved or restored there.
pub(crate) fn keeps_position(cx: &App) -> bool {
    cx.compositor_name() != "Wayland"
}

/// The bounds the window opens with: the saved ones (else the default size) fitted to the
/// work areas of today's displays, cascaded when another instance is running.
pub(crate) fn initial_bounds(session: Option<&Path>, cx: &App) -> WindowBounds {
    let saved = session.and_then(WindowState::load);
    let slot = session.and_then(Path::parent).map_or(0, |dir| {
        let (slot, lock) = dt_ui::window_state::claim_instance_slot(dir);
        if let Some(lock) = lock {
            let _ = SLOT_LOCK.set(lock);
        }
        slot
    });
    fitted(saved, slot, cx)
}

/// The bounds of a window with `saved` state (else the default size), fitted to the work areas
/// of today's displays and cascaded by `slot`: the first window's, another window restored, or
/// a new window where a pane was dropped.
pub(crate) fn fitted(saved: Option<WindowState>, slot: usize, cx: &App) -> WindowBounds {
    let mut screens: Vec<Screen> = cx
        .displays()
        .iter()
        .map(|display| Screen {
            bounds: rect(display.bounds()),
            work_area: rect(display.visible_bounds()),
        })
        .collect();
    if let Some(primary) = cx.primary_display().map(|display| rect(display.bounds()))
        && let Some(at) = screens.iter().position(|screen| screen.bounds == primary)
    {
        screens.swap(0, at);
    }
    let (width, height) = DEFAULT_SIZE;
    let state = saved.unwrap_or(WindowState {
        width,
        height,
        x: None,
        y: None,
        maximized: false,
        fullscreen: false,
    });
    let placed = state.place(&screens, MIN_SIZE, slot);
    let window_size = size(px(placed.rect.width), px(placed.rect.height));
    // Without a display there is no origin to give; on Wayland the compositor places windows.
    let bounds = if !screens.is_empty() && keeps_position(cx) {
        Bounds::new(point(px(placed.rect.x), px(placed.rect.y)), window_size)
    } else {
        Bounds::centered(None, window_size, cx)
    };
    if placed.fullscreen {
        WindowBounds::Fullscreen(bounds)
    } else if placed.maximized {
        WindowBounds::Maximized(bounds)
    } else {
        WindowBounds::Windowed(bounds)
    }
}

/// The window's state and bounds as the platform reports them now.
pub(crate) fn current(window: &Window) -> (Mode, Rect) {
    // X11 reports fullscreen only through `is_fullscreen`.
    if window.is_fullscreen() {
        return (Mode::Fullscreen, rect(window.bounds()));
    }
    match window.window_bounds() {
        WindowBounds::Windowed(bounds) => (Mode::Windowed, rect(bounds)),
        WindowBounds::Maximized(bounds) => (Mode::Maximized, rect(bounds)),
        WindowBounds::Fullscreen(bounds) => (Mode::Fullscreen, rect(bounds)),
    }
}
