//! Tabby's tab context menu, opened by the tab's options button or a right click: Close and the
//! other close actions, then Rename and Duplicate.

use crate::settings_ui::{MenuEntry, select_menu};
use crate::workspace::Workspace;
use dt_core::i18n::tr;
use dt_ui::tabs::TabId;
use gpui::{
    Context, KeyDownEvent, MouseButton, Pixels, Point, SharedString, Window, anchored, deferred,
    div, prelude::*, px,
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

/// The actions in menu order, without separators.
pub(crate) fn actions() -> impl Iterator<Item = (TabMenuAction, &'static str)> {
    ITEMS.into_iter().flatten()
}

/// Which tabs an action closes, by position, for a menu opened on `position` of `count` tabs.
pub(crate) fn closed_positions(action: TabMenuAction, position: usize, count: usize) -> Vec<usize> {
    match action {
        TabMenuAction::Close => vec![position],
        TabMenuAction::CloseOthers => (0..count).filter(|p| *p != position).collect(),
        TabMenuAction::CloseRight => (position + 1..count).collect(),
        TabMenuAction::CloseLeft => (0..position.min(count)).collect(),
        TabMenuAction::Rename | TabMenuAction::Duplicate | TabMenuAction::Color => Vec::new(),
    }
}

/// An open tab menu.
pub(crate) struct TabMenu {
    pub tab: TabId,
    pub at: Point<Pixels>,
    pub highlighted: usize,
}

impl Workspace {
    /// Opens the menu of `tab` at a window position.
    pub(crate) fn open_tab_menu(&mut self, tab: TabId, at: Point<Pixels>, cx: &mut Context<Self>) {
        self.tab_menu = Some(TabMenu {
            tab,
            at,
            highlighted: 0,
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
        let count = actions().count();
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
        let Some((action, _)) = actions().nth(index) else {
            return;
        };
        let ids: Vec<TabId> = self.tabs.iter().map(|(id, _)| id).collect();
        let Some(position) = ids.iter().position(|id| *id == menu.tab) else {
            return;
        };
        match action {
            TabMenuAction::Color => {
                let current = self.tabs.get(menu.tab).and_then(|tab| tab.color.clone());
                let items = TAB_COLORS
                    .iter()
                    .map(|(name, value)| crate::palette::PaletteItem {
                        id: value.unwrap_or_default().to_owned(),
                        title: tr(name).to_owned(),
                        detail: (current.as_deref() == *value).then(|| "\u{2713}".to_owned()),
                    })
                    .collect();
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

    /// The open menu, drawn above everything at the click position.
    pub(crate) fn render_tab_menu(&self, cx: &mut Context<Self>) -> Option<impl IntoElement> {
        let menu = self.tab_menu.as_ref()?;
        let theme = self.theme;
        let mut entries = Vec::new();
        let mut index = 0;
        for item in ITEMS {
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
        let labels: Vec<&str> = actions().map(|(_, label)| label).collect();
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
