//! Profiles & connections, until Task 5 copies Tabby's page.

use super::super::{Settings, SettingsEvent};
use crate::icons;
use crate::profile_editor::{ProfileEditor, ProfileEditorEvent};
use dt_core::profile_form::{self, ProfileForm};
use gpui::{
    AppContext, Context, InteractiveElement, ParentElement, StatefulInteractiveElement, Styled,
    Window, div, prelude::FluentBuilder, px, rgb, svg,
};

impl Settings {
    pub(in crate::settings) fn open_editor(
        &mut self,
        form: ProfileForm,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (config, theme) = (self.config.clone(), self.theme);
        let editor = cx.new(|cx| ProfileEditor::new(form, config, theme, window, cx));
        let subscription = cx.subscribe_in(&editor, window, |this, _, event, window, cx| {
            if let ProfileEditorEvent::Saved(profile) = event {
                let id = profile.id.clone();
                profile_form::save(&mut this.config, (**profile).clone());
                if let Some(index) = this.config.profiles.iter().position(|p| p.id == id) {
                    this.row = index + 1;
                }
                cx.emit(SettingsEvent::Changed(Box::new(this.config.clone())));
            }
            this.editor = None;
            window.focus(&this.focus);
            cx.notify();
        });
        self.editor = Some((editor, subscription));
        cx.notify();
    }

    fn duplicate_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        if let Some(copy) = profile_form::duplicate(&mut self.config, id) {
            if let Some(index) = self.config.profiles.iter().position(|p| p.id == copy) {
                self.row = index + 1;
            }
            cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        }
        cx.notify();
    }

    /// The first press asks for confirmation, the second deletes.
    pub(in crate::settings) fn delete_profile(&mut self, id: &str, cx: &mut Context<Self>) {
        if self.confirm_delete.as_deref() != Some(id) {
            self.confirm_delete = Some(id.to_owned());
        } else if profile_form::delete(&mut self.config, id) {
            self.confirm_delete = None;
            self.row = self.row.min(self.config.profiles.len());
            cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        }
        cx.notify();
    }

    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(in crate::settings) fn render_profiles(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let icon_button = |id: (&'static str, usize), icon: &'static str, color: u32| {
            div()
                .id(id)
                .flex_none()
                .p(px(5.0))
                .rounded(px(3.0))
                .cursor_pointer()
                .hover(|button| button.bg(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.1)))
                .child(svg().path(icon).size(px(14.0)).text_color(rgb(color)))
        };
        let new_selected = self.row == 0;
        let mut list = div().flex().flex_col().gap(px(2.0)).child(
            div()
                .id("profile-new")
                .flex()
                .items_center()
                .gap_2()
                .px_3()
                .py_1()
                .rounded(px(3.0))
                .cursor_pointer()
                .when(new_selected, |row| row.bg(rgb(theme.selection_bg)))
                .text_color(rgb(theme.accent))
                .child(
                    svg()
                        .path(icons::PLUS)
                        .size(px(14.0))
                        .text_color(rgb(theme.accent)),
                )
                .child("New profile")
                .on_click(cx.listener(|this, _, window, cx| {
                    this.row = 0;
                    this.change(1, window, cx);
                })),
        );
        // Grouped as in Tabby's list: each group under its name, ungrouped profiles last.
        let mut order: Vec<usize> = (0..self.config.profiles.len()).collect();
        order.sort_by_key(|&index| {
            let group = self.config.profiles[index].group.clone();
            (group.is_none(), group.unwrap_or_default())
        });
        let mut last_group: Option<Option<String>> = None;
        for index in order {
            let profile = &self.config.profiles[index];
            if last_group.as_ref() != Some(&profile.group) {
                last_group = Some(profile.group.clone());
                list = list.child(
                    div()
                        .px_3()
                        .pt_2()
                        .text_size(px(11.0))
                        .text_color(rgb(theme.muted))
                        .child(
                            profile
                                .group
                                .clone()
                                .unwrap_or_else(|| "Ungrouped".to_owned())
                                .to_uppercase(),
                        ),
                );
            }
            let row_index = index + 1;
            let selected = self.row == row_index;
            let id = profile.id.clone();
            let (run, copy, remove) = (id.clone(), id.clone(), id);
            let confirming = self.confirm_delete.as_deref() == Some(remove.as_str());
            list = list.child(
                div()
                    .id(("profile-row", index))
                    .group("profile-row")
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py_1()
                    .rounded(px(3.0))
                    .cursor_pointer()
                    .when(selected, |row| row.bg(rgb(theme.selection_bg)))
                    .hover(|row| row.bg(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.05)))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.row = row_index;
                        this.change(1, window, cx);
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .flex_1()
                            .min_w_0()
                            .child(
                                div()
                                    .text_color(rgb(theme.foreground))
                                    .child(profile.name.clone()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(rgb(theme.muted))
                                    .child(profile_form::describe(profile)),
                            ),
                    )
                    .child(
                        icon_button(("profile-run", index), icons::RUN, theme.foreground).on_click(
                            cx.listener(move |_, _, _, cx| {
                                cx.stop_propagation();
                                cx.emit(SettingsEvent::RunProfile(run.clone()));
                            }),
                        ),
                    )
                    .child(
                        icon_button(("profile-copy", index), icons::DUPLICATE, theme.foreground)
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.duplicate_profile(&copy, cx);
                            })),
                    )
                    .child(
                        icon_button(("profile-delete", index), icons::DELETE, theme.ansi[1])
                            .when(confirming, |button| {
                                button
                                    .bg(gpui::Hsla::from(rgb(theme.ansi[1])).opacity(0.2))
                                    .child(
                                        div()
                                            .text_size(px(12.0))
                                            .text_color(rgb(theme.ansi[1]))
                                            .child("Delete?"),
                                    )
                                    .flex()
                                    .gap_1()
                            })
                            .on_click(cx.listener(move |this, _, _, cx| {
                                cx.stop_propagation();
                                this.delete_profile(&remove, cx);
                            })),
                    ),
            );
        }
        list
    }
}
