//! Tabby's docking and its global "Toggle terminal window" hotkey.
//!
//! On X11 the app's own connection moves the window to a side of the primary monitor, keeps it
//! on top, and maps or unmaps it; a thread grabs the hotkey on the root window and blocks until a
//! key or a stop message arrives.
//!
//! All of it is off until the user docks the window or sets the hotkey in the config: then no
//! thread or X connection exists, and Ctrl-Space (Tabby's default chord) reaches the terminal.
//!
//! GNOME on Wayland lets an application neither grab global keys nor place its window, so there
//! the in-app hotkey only minimizes. Windows and macOS are done with their builds.

use crate::workspace::Workspace;
use dt_config::{Appearance, Dock};
use gpui::{Context, Window};

/// What was last applied, so `sync` does nothing while it does not change.
#[derive(Clone, Debug, PartialEq)]
struct Applied {
    dock: Dock,
    on_top: bool,
    fill: f32,
    space: f32,
    hotkey: Vec<String>,
    /// The hotkey was set in the config, not taken from the defaults.
    explicit: bool,
}

/// Whether docking or the toggle-window hotkey is in use: the window is docked, or the user set
/// the hotkey. Otherwise nothing is grabbed or connected and the in-app chord is not consumed.
#[must_use]
pub(crate) fn quake_enabled(dock: Dock, explicit_hotkey: bool) -> bool {
    dock != Dock::Off || explicit_hotkey
}

/// Docking state for the workspace's window.
#[derive(Default)]
pub(crate) struct QuakeState {
    applied: Option<Applied>,
    /// The window was placed again once it first became active: a window manager may still
    /// apply its own geometry while it maps the window after the first render.
    placed_when_active: bool,
    #[cfg(target_os = "linux")]
    x11: Option<x11::Docker>,
    #[cfg(target_os = "linux")]
    grab: Option<x11::Grab>,
}

/// `dock` on the monitor `(x, y, width, height)`: the window's `(x, y, width, height)`.
#[must_use]
#[cfg_attr(
    not(target_os = "linux"),
    allow(dead_code, reason = "docking is X11 only for now")
)]
pub(crate) fn dock_rect(
    dock: Dock,
    fill: f32,
    space: f32,
    monitor: (i32, i32, u32, u32),
) -> Option<(i32, i32, u32, u32)> {
    let (mx, my, mw, mh) = monitor;
    let part = |total: u32, fraction: f32| {
        #[allow(
            clippy::cast_possible_truncation,
            clippy::cast_sign_loss,
            clippy::cast_precision_loss,
            reason = "screen sizes, fractions clamped to 0..=1"
        )]
        let value = (total as f32 * fraction.clamp(0.05, 1.0)).round() as u32;
        value.max(1)
    };
    let centered = |start: i32, total: u32, size: u32| {
        start + i32::try_from(total.saturating_sub(size) / 2).unwrap_or(0)
    };
    let far = |start: i32, total: u32, size: u32| {
        start + i32::try_from(total.saturating_sub(size)).unwrap_or(0)
    };
    Some(match dock {
        Dock::Off => return None,
        Dock::Top | Dock::Bottom => {
            let (w, h) = (part(mw, space), part(mh, fill));
            let y = if dock == Dock::Top {
                my
            } else {
                far(my, mh, h)
            };
            (centered(mx, mw, w), y, w, h)
        }
        Dock::Left | Dock::Right => {
            let (w, h) = (part(mw, fill), part(mh, space));
            let x = if dock == Dock::Left {
                mx
            } else {
                far(mx, mw, w)
            };
            (x, centered(my, mh, h), w, h)
        }
    })
}

const DEFAULT_HOTKEY: &[&str] = &["Ctrl-Space"];

impl Applied {
    /// Whether `appearance` and `hotkey` are what was applied, without allocating.
    fn matches(&self, appearance: &Appearance, hotkey: Option<&Vec<String>>) -> bool {
        let same_hotkey = match hotkey {
            Some(keys) => *keys == self.hotkey,
            None => DEFAULT_HOTKEY.iter().eq(self.hotkey.iter()),
        };
        same_hotkey
            && self.explicit == hotkey.is_some()
            && self.dock == appearance.dock
            && self.on_top == appearance.dock_always_on_top
            && self.fill.to_bits() == appearance.dock_fill.to_bits()
            && self.space.to_bits() == appearance.dock_space.to_bits()
    }
}

impl Workspace {
    fn wanted_quake(&self) -> Applied {
        let appearance: &Appearance = &self.config.appearance;
        let hotkey = self
            .config
            .hotkeys
            .get("toggle-window")
            .cloned()
            .unwrap_or_else(|| DEFAULT_HOTKEY.iter().map(|key| (*key).to_owned()).collect());
        Applied {
            dock: appearance.dock,
            on_top: appearance.dock_always_on_top,
            fill: appearance.dock_fill,
            space: appearance.dock_space,
            hotkey,
            explicit: self.config.hotkeys.contains_key("toggle-window"),
        }
    }

    /// Whether the toggle-window hotkey acts; when not, its chord goes to the terminal.
    pub(crate) fn quake_enabled(&self) -> bool {
        self.module_enabled(dt_mod_quake::ID)
            && quake_enabled(
                self.config.appearance.dock,
                self.config.hotkeys.contains_key("toggle-window"),
            )
    }

    /// Applies docking and the global hotkey when the settings change; runs on every render,
    /// so it compares without allocating.
    pub(crate) fn sync_quake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Docking and its hotkey belong to the first window.
        if self.secondary {
            return;
        }
        // With the module off: no grab, no X11 connection; drops them once if they were set.
        if !self.module_enabled(dt_mod_quake::ID) {
            if self
                .quake
                .applied
                .as_ref()
                .is_some_and(|applied| quake_enabled(applied.dock, applied.explicit))
            {
                let off = Applied {
                    dock: Dock::Off,
                    explicit: false,
                    ..self.wanted_quake()
                };
                self.quake.applied = Some(off.clone());
                #[cfg(target_os = "linux")]
                self.sync_x11_quake(&off, true, window, cx);
            }
            return;
        }
        let first_active = !self.quake.placed_when_active && window.is_window_active();
        if first_active {
            self.quake.placed_when_active = true;
        }
        let hotkey = self.config.hotkeys.get("toggle-window");
        if !first_active
            && self
                .quake
                .applied
                .as_ref()
                .is_some_and(|applied| applied.matches(&self.config.appearance, hotkey))
        {
            return;
        }
        let wanted = self.wanted_quake();
        let previous = self.quake.applied.replace(wanted.clone());
        let new_hotkey = previous.is_none_or(|previous| {
            previous.hotkey != wanted.hotkey || previous.explicit != wanted.explicit
        });
        #[cfg(target_os = "linux")]
        self.sync_x11_quake(&wanted, new_hotkey, window, cx);
        #[cfg(not(target_os = "linux"))]
        let _ = (wanted, new_hotkey, window, cx);
    }

    /// The hotkey inside the app, or from the global grab: hide a shown window, show a hidden
    /// one. Without X11 it minimizes.
    #[cfg_attr(
        not(target_os = "linux"),
        allow(clippy::unused_self, reason = "X11 only")
    )]
    pub(crate) fn toggle_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(target_os = "linux")]
        if let Some(docker) = &self.quake.x11 {
            let rect = self.quake.applied.as_ref().and_then(|applied| {
                docker.monitor().and_then(|monitor| {
                    dock_rect(applied.dock, applied.fill, applied.space, monitor)
                })
            });
            docker.toggle(rect);
            cx.notify();
            return;
        }
        let _ = cx;
        window.minimize_window();
    }

    #[cfg(target_os = "linux")]
    fn sync_x11_quake(
        &mut self,
        wanted: &Applied,
        new_hotkey: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use raw_window_handle::{HasWindowHandle, RawWindowHandle};
        if !quake_enabled(wanted.dock, wanted.explicit) {
            // Off: release the grab, its thread and both connections; a window that was docked
            // stops being kept on top first.
            self.quake.grab = None;
            if let Some(docker) = self.quake.x11.take() {
                docker.undock();
            }
            return;
        }
        let id = window
            .window_handle()
            .ok()
            .and_then(|handle| match handle.as_raw() {
                RawWindowHandle::Xcb(handle) => Some(handle.window.get()),
                RawWindowHandle::Xlib(handle) => u32::try_from(handle.window).ok(),
                _ => None,
            });
        let Some(id) = id else {
            // Wayland: nothing can be placed or grabbed.
            return;
        };
        if self.quake.x11.is_none() {
            self.quake.x11 = x11::Docker::connect(id);
        }
        let Some(docker) = &self.quake.x11 else {
            return;
        };
        match docker
            .monitor()
            .and_then(|monitor| dock_rect(wanted.dock, wanted.fill, wanted.space, monitor))
        {
            Some(rect) => docker.place(rect, wanted.on_top),
            // Undocked windows are never kept on top.
            None => docker.undock(),
        }
        // Keep a running grab while the chord is the same; start one after docking turns on.
        if !new_hotkey && self.quake.grab.is_some() {
            return;
        }
        // A new grab replaces the old one, which stops its thread.
        self.quake.grab = None;
        let Some(chord) = wanted.hotkey.first() else {
            return;
        };
        let (presses, mut events) = futures::channel::mpsc::unbounded::<()>();
        self.quake.grab = x11::Grab::start(chord, presses);
        tracing::debug!(
            chord,
            grabbed = self.quake.grab.is_some(),
            "toggle-window hotkey"
        );
        if self.quake.grab.is_some() {
            cx.spawn_in(window, async move |this, cx| {
                use futures::StreamExt;
                while events.next().await.is_some() {
                    if this.update_in(cx, Workspace::toggle_window).is_err() {
                        break;
                    }
                }
            })
            .detach();
        }
    }
}

#[cfg(target_os = "linux")]
mod x11 {
    use futures::channel::mpsc::UnboundedSender;
    use x11rb::connection::Connection;
    use x11rb::protocol::randr::ConnectionExt as _;
    use x11rb::protocol::xproto::{
        AtomEnum, ClientMessageEvent, ConfigureWindowAux, ConnectionExt as _, CreateWindowAux,
        EventMask, GrabMode, MapState, ModMask, StackMode, Window, WindowClass,
    };
    use x11rb::rust_connection::RustConnection;

    /// The app's window, moved and shown through our own connection.
    pub(super) struct Docker {
        conn: RustConnection,
        root: Window,
        window: Window,
    }

    impl Docker {
        pub(super) fn connect(window: Window) -> Option<Self> {
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            // The id is gpui's client window; the window manager may have reparented it, and
            // moving the client is what EWMH window managers honour.
            Some(Self { conn, root, window })
        }

        /// The primary monitor, else the first, else the whole screen.
        pub(super) fn monitor(&self) -> Option<(i32, i32, u32, u32)> {
            let reply = self
                .conn
                .randr_get_monitors(self.root, true)
                .ok()
                .and_then(|cookie| cookie.reply().ok());
            if let Some(reply) = reply {
                let monitor = reply
                    .monitors
                    .iter()
                    .find(|monitor| monitor.primary)
                    .or_else(|| reply.monitors.first());
                if let Some(m) = monitor {
                    return Some((
                        i32::from(m.x),
                        i32::from(m.y),
                        u32::from(m.width),
                        u32::from(m.height),
                    ));
                }
            }
            let geometry = self.conn.get_geometry(self.root).ok()?.reply().ok()?;
            Some((0, 0, u32::from(geometry.width), u32::from(geometry.height)))
        }

        fn atom(&self, name: &[u8]) -> Option<u32> {
            Some(self.conn.intern_atom(false, name).ok()?.reply().ok()?.atom)
        }

        /// EWMH `_NET_WM_STATE`: 1 adds `state`, 0 removes it.
        fn wm_state(&self, add: bool, state: &[u8]) {
            let (Some(kind), Some(state)) = (self.atom(b"_NET_WM_STATE"), self.atom(state)) else {
                return;
            };
            let event =
                ClientMessageEvent::new(32, self.window, kind, [u32::from(add), state, 0, 1, 0]);
            let _ = self.conn.send_event(
                false,
                self.root,
                EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                event,
            );
        }

        pub(super) fn place(&self, (x, y, width, height): (i32, i32, u32, u32), on_top: bool) {
            let aux = ConfigureWindowAux::new()
                .x(x)
                .y(y)
                .width(width)
                .height(height)
                .stack_mode(StackMode::ABOVE);
            let _ = self.conn.configure_window(self.window, &aux);
            self.wm_state(on_top, b"_NET_WM_STATE_ABOVE");
            let _ = self.conn.flush();
        }

        pub(super) fn undock(&self) {
            self.wm_state(false, b"_NET_WM_STATE_ABOVE");
            let _ = self.conn.flush();
        }

        fn shown(&self) -> bool {
            self.conn
                .get_window_attributes(self.window)
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .is_some_and(|attributes| attributes.map_state == MapState::VIEWABLE)
        }

        fn focused(&self) -> bool {
            self.conn
                .get_input_focus()
                .ok()
                .and_then(|cookie| cookie.reply().ok())
                .is_some_and(|focus| focus.focus == self.window)
        }

        /// Hides a shown and focused window; otherwise shows it at `rect` and focuses it.
        pub(super) fn toggle(&self, rect: Option<(i32, i32, u32, u32)>) {
            let (shown, focused) = (self.shown(), self.focused());
            tracing::debug!(shown, focused, "toggle-window");
            if shown && focused {
                let _ = self.conn.unmap_window(self.window);
            } else {
                let _ = self.conn.map_window(self.window);
                if let Some((x, y, width, height)) = rect {
                    let aux = ConfigureWindowAux::new()
                        .x(x)
                        .y(y)
                        .width(width)
                        .height(height);
                    let _ = self.conn.configure_window(self.window, &aux);
                }
                let aux = ConfigureWindowAux::new().stack_mode(StackMode::ABOVE);
                let _ = self.conn.configure_window(self.window, &aux);
                // EWMH activation, which window managers turn into focus.
                if let Some(active) = self.atom(b"_NET_ACTIVE_WINDOW") {
                    let event = ClientMessageEvent::new(32, self.window, active, [2, 0, 0, 0, 0]);
                    let _ = self.conn.send_event(
                        false,
                        self.root,
                        EventMask::SUBSTRUCTURE_REDIRECT | EventMask::SUBSTRUCTURE_NOTIFY,
                        event,
                    );
                }
            }
            let _ = self.conn.flush();
        }
    }

    /// A chord in Tabby's text: modifiers and an X keysym.
    fn parse_chord(chord: &str) -> Option<(ModMask, u32)> {
        let mut mods = ModMask::from(0u16);
        let mut key = None;
        for part in chord.split('-').filter(|part| !part.is_empty()) {
            match part {
                "Ctrl" => mods |= ModMask::CONTROL,
                "Shift" => mods |= ModMask::SHIFT,
                "Alt" => mods |= ModMask::M1,
                "Meta" | "Super" | "Cmd" => mods |= ModMask::M4,
                key_name => key = keysym(key_name),
            }
        }
        Some((mods, key?))
    }

    fn keysym(name: &str) -> Option<u32> {
        Some(match name {
            "Space" => 0x20,
            "`" => 0x60,
            "Enter" | "Return" => 0xff0d,
            "Escape" => 0xff1b,
            "Tab" => 0xff09,
            _ => {
                if let Some(number) = name.strip_prefix('F').and_then(|n| n.parse::<u32>().ok()) {
                    return (1..=24).contains(&number).then_some(0xffbd + number);
                }
                let mut chars = name.chars();
                let (Some(only), None) = (chars.next(), chars.next()) else {
                    return None;
                };
                u32::from(only.to_ascii_lowercase())
            }
        })
    }

    /// The global grab; dropping it stops the thread.
    pub(super) struct Grab {
        conn: RustConnection,
        wake: Window,
    }

    impl Drop for Grab {
        fn drop(&mut self) {
            // A message to the thread's own window wakes it to exit.
            let event = ClientMessageEvent::new(32, self.wake, AtomEnum::NONE, [0; 5]);
            let _ = self
                .conn
                .send_event(false, self.wake, EventMask::NO_EVENT, event);
            let _ = self.conn.flush();
        }
    }

    impl Grab {
        pub(super) fn start(chord: &str, presses: UnboundedSender<()>) -> Option<Self> {
            let (mods, sym) = parse_chord(chord)?;
            let (conn, screen) = x11rb::connect(None).ok()?;
            let root = conn.setup().roots.get(screen)?.root;
            let (min, max) = (conn.setup().min_keycode, conn.setup().max_keycode);
            let mapping = conn
                .get_keyboard_mapping(min, max - min + 1)
                .ok()?
                .reply()
                .ok()?;
            let per = usize::from(mapping.keysyms_per_keycode);
            let index = mapping
                .keysyms
                .chunks(per.max(1))
                .position(|syms| syms.contains(&sym))?;
            let keycode = min.saturating_add(u8::try_from(index).ok()?);
            let wake = conn.generate_id().ok()?;
            conn.create_window(
                0,
                wake,
                root,
                0,
                0,
                1,
                1,
                0,
                WindowClass::INPUT_ONLY,
                0,
                &CreateWindowAux::new(),
            )
            .ok()?;
            // The same chord with Caps Lock and Num Lock on.
            for extra in [
                0u16,
                u16::from(ModMask::LOCK),
                u16::from(ModMask::M2),
                u16::from(ModMask::LOCK | ModMask::M2),
            ] {
                // Another client holding the chord answers BadAccess.
                if let Err(error) = conn
                    .grab_key(
                        false,
                        root,
                        mods | ModMask::from(extra),
                        keycode,
                        GrabMode::ASYNC,
                        GrabMode::ASYNC,
                    )
                    .ok()?
                    .check()
                {
                    tracing::warn!(chord, %error, "toggle-window hotkey is taken by another client");
                    return None;
                }
            }
            conn.flush().ok()?;
            let (control, _) = x11rb::connect(None).ok()?;
            std::thread::Builder::new()
                .name("quake-hotkey".to_owned())
                .spawn(move || {
                    while let Ok(event) = conn.wait_for_event() {
                        match event {
                            x11rb::protocol::Event::KeyPress(_) => {
                                tracing::debug!("toggle-window hotkey pressed");
                                if presses.unbounded_send(()).is_err() {
                                    break;
                                }
                            }
                            x11rb::protocol::Event::ClientMessage(message)
                                if message.window == wake =>
                            {
                                break;
                            }
                            _ => {}
                        }
                    }
                    // Closing the connection releases the grab.
                })
                .ok()?;
            Some(Self {
                conn: control,
                wake,
            })
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn chords_become_keysyms() {
            assert_eq!(parse_chord("Ctrl-Space"), Some((ModMask::CONTROL, 0x20)));
            assert_eq!(parse_chord("F12"), Some((ModMask::from(0u16), 0xffc9)));
            assert_eq!(
                parse_chord("Ctrl-Shift-T"),
                Some((ModMask::CONTROL | ModMask::SHIFT, u32::from(b't')))
            );
            assert_eq!(parse_chord("Ctrl-Unknownkey"), None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quake_is_off_until_docked_or_the_hotkey_is_set() {
        assert!(!quake_enabled(Dock::Off, false));
        assert!(quake_enabled(Dock::Off, true));
        for dock in [Dock::Top, Dock::Left, Dock::Right, Dock::Bottom] {
            assert!(quake_enabled(dock, false));
        }
    }

    #[test]
    fn dock_rects_follow_tabby() {
        let monitor = (0, 0, 1920, 1080);
        assert_eq!(dock_rect(Dock::Off, 0.5, 1.0, monitor), None);
        assert_eq!(
            dock_rect(Dock::Top, 0.5, 1.0, monitor),
            Some((0, 0, 1920, 540))
        );
        assert_eq!(
            dock_rect(Dock::Bottom, 0.5, 1.0, monitor),
            Some((0, 540, 1920, 540))
        );
        assert_eq!(
            dock_rect(Dock::Left, 0.25, 1.0, monitor),
            Some((0, 0, 480, 1080))
        );
        assert_eq!(
            dock_rect(Dock::Right, 0.25, 0.5, monitor),
            Some((1440, 270, 480, 540))
        );
        // A second monitor to the right.
        assert_eq!(
            dock_rect(Dock::Top, 0.5, 0.5, (1920, 0, 2560, 1440)),
            Some((2560, 0, 1280, 720))
        );
    }
}
