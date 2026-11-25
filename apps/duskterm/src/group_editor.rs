//! Tabby's profile group editor (`editProfileGroupModal`): Name, Parent Group and Icon, then
//! Save or Cancel. Tab moves between fields; on Parent Group, Up and Down change the parent.

use crate::text_field::{TextField, TextFieldEvent};
use dt_config::ProfileGroup;
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Render,
    Subscription, Window, div, font, prelude::*, px, rgb,
};

pub(crate) enum GroupEditorEvent {
    Saved(ProfileGroup),
    Cancelled,
}

pub(crate) struct GroupEditor {
    group: ProfileGroup,
    name: Entity<TextField>,
    icon: Entity<TextField>,
    /// Possible parents as (id, name); `parent` indexes it, `None` is "Ungrouped".
    parents: Vec<(String, String)>,
    parent: Option<usize>,
    parent_focus: FocusHandle,
    theme: Theme,
    _subscriptions: [Subscription; 2],
}

impl EventEmitter<GroupEditorEvent> for GroupEditor {}

impl GroupEditor {
    pub(crate) fn new(
        group: ProfileGroup,
        parents: Vec<(String, String)>,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let name = cx.new(|cx| TextField::new(&group.name, "", theme, cx));
        let icon_text = group.icon.clone().unwrap_or_default();
        let icon = cx.new(|cx| TextField::new(&icon_text, "far fa-folder", theme, cx));
        let parent = group
            .parent
            .as_ref()
            .and_then(|id| parents.iter().position(|(candidate, _)| candidate == id));
        let on_name = cx.subscribe_in(&name, window, |this, _, event, window, cx| {
            this.on_field(event, 0, window, cx);
        });
        let on_icon = cx.subscribe_in(&icon, window, |this, _, event, window, cx| {
            this.on_field(event, 2, window, cx);
        });
        window.focus(&name.read(cx).focus_handle());
        Self {
            group,
            name,
            icon,
            parents,
            parent,
            parent_focus: cx.focus_handle(),
            theme,
            _subscriptions: [on_name, on_icon],
        }
    }

    fn focus_field(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match index % 3 {
            0 => window.focus(&self.name.read(cx).focus_handle()),
            1 => window.focus(&self.parent_focus),
            _ => window.focus(&self.icon.read(cx).focus_handle()),
        }
    }

    fn on_field(
        &mut self,
        event: &TextFieldEvent,
        index: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Submit => self.save(cx),
            TextFieldEvent::Cancel => cx.emit(GroupEditorEvent::Cancelled),
            TextFieldEvent::Next { back } => {
                self.focus_field(if *back { index + 2 } else { index + 1 }, window, cx);
            }
            TextFieldEvent::Changed => {}
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        let mut group = self.group.clone();
        self.name.read(cx).text().trim().clone_into(&mut group.name);
        let icon = self.icon.read(cx).text().trim().to_owned();
        group.icon = (!icon.is_empty()).then_some(icon);
        group.parent = self
            .parent
            .and_then(|index| self.parents.get(index))
            .map(|(id, _)| id.clone());
        cx.emit(GroupEditorEvent::Saved(group));
    }

    /// Steps the parent: Ungrouped, then each possible parent.
    fn step_parent(&mut self, forward: bool) {
        let count = self.parents.len() + 1;
        let current = self.parent.map_or(0, |index| index + 1);
        let next = if forward {
            (current + 1) % count
        } else {
            (current + count - 1) % count
        };
        self.parent = next.checked_sub(1);
    }

    fn on_parent_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        match event.keystroke.key.as_str() {
            "down" | "right" => self.step_parent(true),
            "up" | "left" => self.step_parent(false),
            "tab" => {
                let next = if event.keystroke.modifiers.shift {
                    0
                } else {
                    2
                };
                self.focus_field(next, window, cx);
            }
            "enter" if !event.is_held => self.save(cx),
            "escape" => cx.emit(GroupEditorEvent::Cancelled),
            _ => {}
        }
        cx.notify();
    }
}

impl Render for GroupEditor {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let label = |text: &'static str| {
            div()
                .text_size(px(12.0))
                .text_color(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.6))
                .child(tr(text))
        };
        let parent_name = self
            .parent
            .and_then(|index| self.parents.get(index))
            .map_or_else(|| tr("Ungrouped").to_owned(), |(_, name)| name.clone());
        let parent_focused = self.parent_focus.is_focused(window);
        let parent = crate::settings_ui::select_button("group-parent", parent_name, true, theme)
            .track_focus(&self.parent_focus)
            .on_key_down(cx.listener(Self::on_parent_key))
            .when(parent_focused, |button| {
                button.border_color(rgb(theme.accent))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.parent_focus);
                this.step_parent(true);
                cx.notify();
            }));
        let title = if self.group.name.is_empty() {
            tr("New profile group").to_owned()
        } else {
            self.group.name.clone()
        };
        let button = |id: &'static str, text: &'static str, primary: bool| {
            div()
                .id(id)
                .px_3()
                .py_1()
                .rounded(px(4.0))
                .cursor_pointer()
                .when(primary, |b| {
                    b.bg(rgb(theme.accent)).text_color(rgb(theme.background))
                })
                .when(!primary, |b| {
                    b.bg(rgb(theme.ansi[1])).text_color(rgb(theme.background))
                })
                .child(tr(text))
        };
        div()
            .absolute()
            .inset_0()
            .occlude()
            .flex()
            .items_center()
            .justify_center()
            .bg(gpui::Hsla::from(rgb(0x00_00_00)).opacity(0.5))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(
                div()
                    .w(px(520.0))
                    .flex()
                    .flex_col()
                    .gap_3()
                    .p_4()
                    .rounded(px(6.0))
                    .bg(rgb(theme.panel))
                    .font(font(FONT_FAMILY))
                    .text_size(px(14.0))
                    .text_color(rgb(theme.foreground))
                    .child(div().text_size(px(20.0)).child(title))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("Name"))
                            .child(self.name.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("Parent Group"))
                            .child(parent),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(label("Icon"))
                            .child(self.icon.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .justify_end()
                            .gap_2()
                            .child(
                                button("group-save", "Save", true)
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            )
                            .child(button("group-cancel", "Cancel", false).on_click(
                                cx.listener(|_, _, _, cx| cx.emit(GroupEditorEvent::Cancelled)),
                            )),
                    ),
            )
    }
}
