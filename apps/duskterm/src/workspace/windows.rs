//! The app's other windows (owner, 2026-11-27): a pane dragged out of a window opens a new one
//! with that pane, its terminal running as it was. Before this the app had one window.
//!
//! Each window is a [`Workspace`]. The first one owns the session (its lock and file) and saves
//! the others with it, each as an entry of `windows` in `session.toml`; a restart opens them
//! again. When the owner closes while others stay open, the first of them takes the session
//! over. Each window follows its own close rules for its last tab, and the app quits when its
//! last window closes. Every window reads the configuration file and follows its changes; the
//! docking hotkey, the updater and the automatic sync stay with the owner.

use super::{PaneSlot, Tab, Workspace};
use crate::pane::TerminalPane;
use dt_ui::pane_move::{Destination, move_to_tab, take_pane};
use dt_ui::session::WindowSession;
use dt_ui::split::{PaneId, SplitTree};
use dt_ui::tabs::TabId;
use dt_ui::window_state::WindowState;
use gpui::{
    App, AppContext, Context, Entity, Pixels, Point, Window, WindowBounds, WindowHandle, px,
};
use std::cell::RefCell;
use std::rc::Rc;

/// Where the dropped pane's bar sits in its new window, from the window's corner: under the
/// pointer, below the tab bar.
const DROP_OFFSET: (f32, f32) = (40.0, 50.0);
/// The tab bar above the pane in its new window.
const TAB_BAR: f32 = 38.0;

/// What another window starts with.
pub(crate) enum WindowSeed {
    /// A pane dragged out of a window, its terminal running.
    Pane(Entity<TerminalPane>),
    /// A window of the last session.
    Stored(WindowSession),
}

impl Workspace {
    /// Opens another window at `bounds` with `seed`. When the platform cannot open it, the seed
    /// comes back.
    fn open_window(seed: WindowSeed, bounds: WindowBounds, cx: &mut App) -> Option<WindowSeed> {
        let cell = Rc::new(RefCell::new(Some(seed)));
        let taken = cell.clone();
        let opened = cx.open_window(crate::app::window_options(bounds), move |window, cx| {
            cx.new(|cx| {
                let seed = taken.borrow_mut().take();
                match seed {
                    Some(seed) => Self::new_window(seed, window, cx),
                    None => Self::new(None, window, cx),
                }
            })
        });
        if let Err(error) = opened {
            tracing::warn!(%error, "could not open another window");
            return cell.borrow_mut().take();
        }
        None
    }

    /// The tabs another window starts with.
    pub(super) fn plant(&mut self, seed: WindowSeed, window: &mut Window, cx: &mut Context<Self>) {
        match seed {
            WindowSeed::Pane(pane) => self.adopt_pane(pane, window, cx),
            WindowSeed::Stored(stored) => {
                for state in stored.tabs {
                    self.add_stored_tab(state, window, cx);
                }
                self.tabs.activate_index(stored.active);
                if self.tabs.is_empty() {
                    self.on_no_tabs(window, cx);
                    return;
                }
            }
        }
        self.after_change(window, cx);
    }

    /// A pane from another window becomes a tab of this one.
    fn adopt_pane(
        &mut self,
        pane: Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let pin = self.pin_toolbar.clone();
        pane.update(cx, |pane, cx| {
            pane.move_to_window(window, cx);
            pane.set_toolbar_pin(pin);
        });
        let events = cx.subscribe_in(&pane, window, Self::on_pane_event);
        self.tabs.add(Tab::of(SplitTree::new(PaneSlot {
            pane,
            _events: events,
        })));
        self.settings_selected = false;
    }

    /// The windows of the last session other than the first, opened once this one is.
    pub(super) fn reopen_windows(windows: Vec<WindowSession>, cx: &mut Context<Self>) {
        if windows.is_empty() {
            return;
        }
        cx.defer(move |cx| {
            for stored in windows {
                let bounds = crate::window_memory::fitted(stored.window, 0, cx);
                drop(Self::open_window(WindowSeed::Stored(stored), bounds, cx));
            }
        });
    }

    /// The app's other windows.
    pub(super) fn other_windows(&self, cx: &App) -> Vec<WindowHandle<Self>> {
        cx.windows()
            .into_iter()
            .filter(|handle| *handle != self.window_handle)
            .filter_map(|handle| handle.downcast::<Self>())
            .collect()
    }

    /// The other windows' tabs, as the session file keeps them.
    pub(super) fn other_sessions(&self, cx: &App) -> Vec<WindowSession> {
        self.other_windows(cx)
            .into_iter()
            .filter_map(|handle| handle.read(cx).ok())
            .map(|other| {
                let own = other.own_snapshot(cx);
                WindowSession {
                    active: own.active,
                    window: own.window,
                    tabs: own.tabs,
                }
            })
            .filter(|stored| !stored.tabs.is_empty())
            .collect()
    }

    /// Asks the session's owner to save soon: another window changed.
    pub(super) fn save_soon(cx: &mut App) {
        cx.defer(|cx| {
            for handle in cx.windows() {
                if let Some(handle) = handle.downcast::<Self>() {
                    let _ = handle.update(cx, |this, _, cx| {
                        if this.session_path.is_some() {
                            this.schedule_save(cx);
                        }
                    });
                }
            }
        });
    }

    /// This window is going away. The session's owner hands the session to another window
    /// while one is open; otherwise it saves the session one last time.
    pub(super) fn release_session(&mut self, cx: &mut App) {
        if self.session_path.is_some()
            && let Some(heir) = self.other_windows(cx).into_iter().next()
        {
            self.save_task = None;
            let (path, lock) = (self.session_path.take(), self.session_lock.take());
            cx.defer(move |cx| {
                let _ = heir.update(cx, |this, _, cx| {
                    this.session_path = path;
                    this.session_lock = lock;
                    this.secondary = false;
                    this.schedule_save(cx);
                });
            });
            return;
        }
        self.save_on_close(cx);
    }

    /// Pane `pane` of tab `tab` dropped on the tab bar (a tab of its own) or on another tab
    /// (beside that tab's focused pane). A tab left with no pane closes.
    pub(crate) fn move_pane_to_tab(
        &mut self,
        tab: TabId,
        pane: PaneId,
        to: Destination,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "tmux")]
        if self.tmux_move_to_tab(tab, pane, to, cx) {
            return;
        }
        if let Some(moved) = move_to_tab(&mut self.tabs, tab, pane, to, Tab::of) {
            drop(moved.closed);
            self.settings_selected = false;
            self.after_change(window, cx);
        }
    }

    /// Pane `pane` of tab `tab` dropped outside the window at `at` (window coordinates): a new
    /// window opens there with the pane, at the pane's size.
    pub(crate) fn move_pane_to_window(
        &mut self,
        tab: TabId,
        pane: PaneId,
        at: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "tmux")]
        if self.tmux_refuses_window(tab, pane, cx) {
            return;
        }
        let content = self.content.get();
        let Some(rect) = self.tabs.get(tab).and_then(|tab| {
            tab.tree
                .visible_layout()
                .into_iter()
                .find(|(id, _)| *id == pane)
                .map(|(_, rect)| rect)
        }) else {
            return;
        };
        let Some((slot, closed)) = take_pane(&mut self.tabs, tab, pane) else {
            return;
        };
        drop(closed);
        let moved = slot.pane.clone();
        drop(slot);
        let origin = window.bounds().origin + at;
        let (min_width, min_height) = crate::window_memory::MIN_SIZE;
        let state = WindowState {
            width: (rect.w * f32::from(content.size.width)).max(min_width),
            height: (rect.h * f32::from(content.size.height) + TAB_BAR).max(min_height),
            x: Some(f32::from(origin.x - px(DROP_OFFSET.0))),
            y: Some(f32::from(origin.y - px(DROP_OFFSET.1))),
            maximized: false,
            fullscreen: false,
        };
        let source = self.window_handle;
        cx.defer(move |cx| {
            let bounds = crate::window_memory::fitted(Some(state), 0, cx);
            // No window: the pane comes back as a tab of the window it left.
            if let Some(seed) = Self::open_window(WindowSeed::Pane(moved), bounds, cx)
                && let Some(source) = source.downcast::<Self>()
            {
                let _ = source.update(cx, |this, window, cx| this.plant(seed, window, cx));
            }
        });
        if self.tabs.is_empty() {
            self.on_no_tabs(window, cx);
        } else {
            self.after_change(window, cx);
        }
    }
}
