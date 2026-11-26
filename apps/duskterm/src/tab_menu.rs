//! Tabby's tab context menu, opened by the tab's options button or a right click: Close and the
//! other close actions, then Rename and Duplicate, then Disconnect and Reconnect on connection
//! tabs (Tabby's `ReconnectContextMenu`).

use crate::color_picker::{ColorPicker, ColorPickerEvent, format_hex, parse_hex};
use crate::settings_ui::{MenuEntry, select_menu};
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_ui::tabs::TabId;
use gpui::{
    Context, KeyDownEvent, MouseButton, MouseMoveEvent, Pixels, Point, SharedString, Window,
    anchored, deferred, div, prelude::*, px,
};

/// One action of the menu.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum TabMenuAction {
    Close,
    CloseOthers,
    CloseRight,
    CloseLeft,
    Rename,
    Duplicate,
    Color,
    Disconnect,
    Reconnect,
    StartLogging,
    StopLogging,
}

/// Tabby's `TAB_COLORS`: the name and the color, `None` for no color.
pub(crate) const TAB_COLORS: [(&str, Option<&str>); 7] = [
    ("No color", None),
    ("Blue", Some("#0275d8")),
    ("Green", Some("#5cb85c")),
    ("Orange", Some("#f0ad4e")),
    ("Purple", Some("#613d7c")),
    ("Red", Some("#d9534f")),
    ("Yellow", Some("#ffd500")),
];

/// The id of the last tab color entry, which opens the color picker.
pub(crate) const CUSTOM_COLOR: &str = "custom";

/// The tab color list: Tabby's presets, then "Custom…". The tab's color is checked, on the
/// custom entry when it is none of the presets.
pub(crate) fn color_items(current: Option<&str>) -> Vec<crate::palette::PaletteItem> {
    let check = |on: bool| on.then(|| "\u{2713}".to_owned());
    let preset = TAB_COLORS.iter().any(|(_, value)| {
        value.is_some_and(|value| current.is_some_and(|c| c.eq_ignore_ascii_case(value)))
    });
    TAB_COLORS
        .iter()
        .map(|(name, value)| crate::palette::PaletteItem {
            id: value.unwrap_or_default().to_owned(),
            title: tr(name).to_owned(),
            detail: check(match (current, value) {
                (None, None) => true,
                (Some(current), Some(value)) => current.eq_ignore_ascii_case(value),
                _ => false,
            }),
        })
        .chain(std::iter::once(crate::palette::PaletteItem {
            id: CUSTOM_COLOR.to_owned(),
            title: tr("Custom…").to_owned(),
            detail: check(current.is_some() && !preset),
        }))
        .collect()
}

/// The menu's lines: `None` is Tabby's separator between groups.
pub(crate) const ITEMS: [Option<(TabMenuAction, &str)>; 8] = [
    Some((TabMenuAction::Close, "Close")),
    Some((TabMenuAction::CloseOthers, "Close other tabs")),
    Some((TabMenuAction::CloseRight, "Close tabs to the right")),
    Some((TabMenuAction::CloseLeft, "Close tabs to the left")),
    None,
    Some((TabMenuAction::Rename, "Rename")),
    Some((TabMenuAction::Duplicate, "Duplicate")),
    Some((TabMenuAction::Color, "Color")),
];

/// The lines Tabby adds for a tab whose focused pane holds a connection.
const CONNECTION_ITEMS: [Option<(TabMenuAction, &str)>; 3] = [
    None,
    Some((TabMenuAction::Disconnect, "Disconnect")),
    Some((TabMenuAction::Reconnect, "Reconnect")),
];

/// The line of the save-output module: Start logging, or Stop logging while a log is open.
const LOG_START: [Option<(TabMenuAction, &str)>; 2] =
    [None, Some((TabMenuAction::StartLogging, "Start logging"))];
const LOG_STOP: [Option<(TabMenuAction, &str)>; 2] =
    [None, Some((TabMenuAction::StopLogging, "Stop logging"))];

/// The menu's lines for a tab, with the connection lines when it holds one and the logging
/// line when the save-output module is on (`log` says whether a log is open).
fn items(
    connection: bool,
    log: Option<bool>,
) -> impl Iterator<Item = Option<(TabMenuAction, &'static str)>> {
    let extra: &[Option<(TabMenuAction, &str)>] = if connection { &CONNECTION_ITEMS } else { &[] };
    let logging: &[Option<(TabMenuAction, &str)>] = match log {
        None => &[],
        Some(false) => &LOG_START,
        Some(true) => &LOG_STOP,
    };
    ITEMS
        .into_iter()
        .chain(extra.iter().copied())
        .chain(logging.iter().copied())
}

/// The actions in menu order, without separators.
pub(crate) fn actions(
    connection: bool,
    log: Option<bool>,
) -> impl Iterator<Item = (TabMenuAction, &'static str)> {
    items(connection, log).flatten()
}

/// Which tabs an action closes, by position, for a menu opened on `position` of `count` tabs.
pub(crate) fn closed_positions(action: TabMenuAction, position: usize, count: usize) -> Vec<usize> {
    match action {
        TabMenuAction::Close => vec![position],
        TabMenuAction::CloseOthers => (0..count).filter(|p| *p != position).collect(),
        TabMenuAction::CloseRight => (position + 1..count).collect(),
        TabMenuAction::CloseLeft => (0..position.min(count)).collect(),
        TabMenuAction::Rename
        | TabMenuAction::Duplicate
        | TabMenuAction::Color
        | TabMenuAction::Disconnect
        | TabMenuAction::Reconnect
        | TabMenuAction::StartLogging
        | TabMenuAction::StopLogging => Vec::new(),
    }
}

/// An open tab menu.
pub(crate) struct TabMenu {
    pub tab: TabId,
    pub at: Point<Pixels>,
    pub highlighted: usize,
    /// The tab's focused pane holds a connection: the menu offers Disconnect and Reconnect.
    pub connection: bool,
    /// The save-output module is on: whether the focused pane's output is being logged.
    pub log: Option<bool>,
}

impl Workspace {
    /// The focused pane of a tab, which Tabby's tab menu acts on.
    fn tab_pane(&self, tab: TabId) -> Option<gpui::Entity<crate::pane::TerminalPane>> {
        let tree = &self.tabs.get(tab)?.tree;
        tree.get(tree.focused()?).map(|slot| slot.pane.clone())
    }

    /// Opens the menu of `tab` at a window position.
    pub(crate) fn open_tab_menu(&mut self, tab: TabId, at: Point<Pixels>, cx: &mut Context<Self>) {
        let connection = self
            .tab_pane(tab)
            .is_some_and(|pane| pane.read(cx).connection().is_some());
        #[cfg(feature = "save-output")]
        let log = self.module_enabled("save-output").then(|| {
            self.tab_pane(tab)
                .is_some_and(|pane| pane.read(cx).is_logging())
        });
        #[cfg(not(feature = "save-output"))]
        let log = None;
        self.tab_menu = Some(TabMenu {
            tab,
            at,
            highlighted: 0,
            connection,
            log,
        });
        cx.notify();
    }

    /// Keys while the menu is open. Returns false when the menu is closed.
    pub(crate) fn on_tab_menu_key(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(menu) = self.tab_menu.as_mut() else {
            return false;
        };
        cx.stop_propagation();
        let count = actions(menu.connection, menu.log).count();
        match event.keystroke.key.as_str() {
            "up" => menu.highlighted = (menu.highlighted + count - 1) % count,
            "down" => menu.highlighted = (menu.highlighted + 1) % count,
            "enter" | "space" => {
                let index = menu.highlighted;
                self.run_tab_menu(index, window, cx);
            }
            "escape" => self.tab_menu = None,
            _ => {}
        }
        cx.notify();
        true
    }

    fn run_tab_menu(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(menu) = self.tab_menu.take() else {
            return;
        };
        let Some((action, _)) = actions(menu.connection, menu.log).nth(index) else {
            return;
        };
        let ids: Vec<TabId> = self.tabs.iter().map(|(id, _)| id).collect();
        let Some(position) = ids.iter().position(|id| *id == menu.tab) else {
            return;
        };
        match action {
            TabMenuAction::Disconnect | TabMenuAction::Reconnect => {
                // Tabby's notice names the action once it is done.
                if let Some(pane) = self.tab_pane(menu.tab) {
                    let label = if action == TabMenuAction::Disconnect {
                        pane.update(cx, crate::pane::TerminalPane::disconnect);
                        "Disconnect"
                    } else {
                        self.restart_connection(&pane, window, cx);
                        "Reconnect"
                    };
                    pane.update(cx, |pane, _| pane.show_line(tr(label)));
                }
            }
            #[cfg(feature = "save-output")]
            TabMenuAction::StartLogging | TabMenuAction::StopLogging => {
                self.tabs.activate(menu.tab);
                self.toggle_log(action == TabMenuAction::StartLogging, window, cx);
            }
            #[cfg(not(feature = "save-output"))]
            TabMenuAction::StartLogging | TabMenuAction::StopLogging => {}
            TabMenuAction::Color => {
                let current = self.tabs.get(menu.tab).and_then(|tab| tab.color.clone());
                let items = color_items(current.as_deref());
                self.color_tab = Some(menu.tab);
                self.open_overlay(
                    crate::palette::PaletteKind::TabColor,
                    items,
                    String::new(),
                    window,
                    cx,
                );
            }
            TabMenuAction::Rename | TabMenuAction::Duplicate => {
                self.tabs.activate(menu.tab);
                self.select_settings(false, window, cx);
                let id = if action == TabMenuAction::Rename {
                    "rename-tab"
                } else {
                    "duplicate-tab"
                };
                self.run_action(id, window, cx);
            }
            _ => {
                for closed in closed_positions(action, position, ids.len()) {
                    if let Some(id) = ids.get(closed) {
                        self.close_tab(*id, window, cx);
                    }
                }
            }
        }
        cx.notify();
    }

    /// Opens the custom color picker for `color_tab`, on its color or on the accent color.
    pub(crate) fn open_color_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(tab) = self.color_tab else {
            return;
        };
        let initial = self
            .tabs
            .get(tab)
            .and_then(|tab| tab.color.as_deref())
            .and_then(parse_hex)
            .unwrap_or(self.theme.accent);
        let theme = self.theme;
        let picker = cx.new(|cx| ColorPicker::new(initial, theme, window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
            let tab = this.color_tab.take();
            this.color_picker = None;
            if let ColorPickerEvent::Picked(color) = event
                && let Some(tab) = tab.and_then(|tab| this.tabs.get_mut(tab))
            {
                tab.color = Some(format_hex(*color));
            }
            this.after_change(window, cx);
            cx.notify();
        });
        window.focus(&picker.read(cx).focus_handle());
        self.color_picker = Some((picker, subscription));
        cx.notify();
    }

    /// The open color picker in the middle of the window, above the tabs and below questions.
    pub(crate) fn render_color_picker(&self) -> Option<impl IntoElement + use<>> {
        let (picker, _) = self.color_picker.as_ref()?;
        let forward = picker.clone();
        let release = picker.clone();
        let cancel = picker.clone();
        Some(
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .occlude()
                .flex()
                .justify_center()
                .items_start()
                .pt(px(48.0))
                // A drag keeps going outside the panel.
                .on_mouse_move(move |event: &MouseMoveEvent, _, cx| {
                    let pressed = event.pressed_button == Some(MouseButton::Left);
                    forward.update(cx, |picker, cx| picker.drag_to(event.position, pressed, cx));
                })
                .on_mouse_up(MouseButton::Left, move |_, _, cx| {
                    release.update(cx, |picker, _| picker.end_drag());
                })
                .on_mouse_down(MouseButton::Left, move |_, _, cx| {
                    cancel.update(cx, |_, cx| cx.emit(ColorPickerEvent::Cancelled));
                })
                .child(picker.clone()),
        )
    }

    /// The open menu, drawn above everything at the click position.
    pub(crate) fn render_tab_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.tab_menu.as_ref()?;
        let theme = self.theme;
        let mut entries = Vec::new();
        let mut index = 0;
        for item in items(menu.connection, menu.log) {
            match item {
                Some((_, label)) => {
                    entries.push(MenuEntry::Choice {
                        label: SharedString::from(tr(label)),
                        selected: false,
                        highlighted: index == menu.highlighted,
                    });
                    index += 1;
                }
                None => entries.push(MenuEntry::Separator),
            }
        }
        let list = select_menu(entries, theme, |choice, row| {
            row.on_click(cx.listener(move |this, _, window, cx| {
                this.run_tab_menu(choice, window, cx);
            }))
        });
        let at = menu.at;
        Some(
            deferred(
                div()
                    .absolute()
                    .inset_0()
                    .occlude()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, _, cx| {
                            this.tab_menu = None;
                            cx.notify();
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, _, _, cx| {
                            this.tab_menu = None;
                            cx.notify();
                        }),
                    )
                    .child(
                        anchored()
                            .position(at)
                            .snap_to_window()
                            .child(div().occlude().mt(px(2.0)).child(list)),
                    ),
            )
            .with_priority(2),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_follows_tabbys_order() {
        let labels: Vec<&str> = actions(false, None).map(|(_, label)| label).collect();
        assert_eq!(
            labels,
            [
                "Close",
                "Close other tabs",
                "Close tabs to the right",
                "Close tabs to the left",
                "Rename",
                "Duplicate",
                "Color"
            ]
        );
    }

    #[test]
    fn connection_tabs_add_disconnect_and_reconnect() {
        let labels: Vec<&str> = actions(true, None).map(|(_, label)| label).collect();
        assert_eq!(labels[labels.len() - 2..], ["Disconnect", "Reconnect"]);
        assert_eq!(labels.len(), actions(false, None).count() + 2);
    }

    #[test]
    fn logging_line_follows_the_module_and_the_log() {
        let last = |log| actions(false, log).last().map(|(action, _)| action);
        assert_eq!(last(None), Some(TabMenuAction::Color));
        assert_eq!(last(Some(false)), Some(TabMenuAction::StartLogging));
        assert_eq!(last(Some(true)), Some(TabMenuAction::StopLogging));
    }

    #[test]
    fn close_actions_pick_the_right_tabs() {
        assert_eq!(closed_positions(TabMenuAction::Close, 1, 4), [1]);
        assert_eq!(
            closed_positions(TabMenuAction::CloseOthers, 1, 4),
            [0, 2, 3]
        );
        assert_eq!(closed_positions(TabMenuAction::CloseRight, 1, 4), [2, 3]);
        assert_eq!(closed_positions(TabMenuAction::CloseLeft, 1, 4), [0]);
        assert_eq!(
            closed_positions(TabMenuAction::CloseRight, 3, 4),
            Vec::<usize>::new()
        );
        assert_eq!(
            closed_positions(TabMenuAction::Rename, 0, 1),
            Vec::<usize>::new()
        );
    }
}
