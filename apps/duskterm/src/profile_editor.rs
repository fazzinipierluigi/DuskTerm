//! The profile editor of the settings page, as Tabby's: the kind of profile, then its fields.
//! Passwords are not fields: they are asked at connection and kept in the vault or keychain.

use crate::text_field::{TextField, TextFieldEvent};
use dt_config::{Config, ProfileConfig};
use dt_core::profile_form::{FieldId, FormError, ProfileForm, ProfileKind, fields};
use dt_core::theme::Theme;
use gpui::{Context, Entity, EventEmitter, Render, Subscription, Window, div, prelude::*, px, rgb};

pub(crate) enum ProfileEditorEvent {
    Saved(Box<ProfileConfig>),
    Cancelled,
}

pub(crate) struct ProfileEditor {
    form: ProfileForm,
    config: Config,
    inputs: Vec<(FieldId, Entity<TextField>)>,
    error: Option<FormError>,
    theme: Theme,
    subscriptions: Vec<Subscription>,
}

impl EventEmitter<ProfileEditorEvent> for ProfileEditor {}

impl ProfileEditor {
    pub(crate) fn new(
        form: ProfileForm,
        config: Config,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut editor = Self {
            form,
            config,
            inputs: Vec::new(),
            error: None,
            theme,
            subscriptions: Vec::new(),
        };
        editor.build_inputs(window, cx);
        editor.focus_field(0, window, cx);
        editor
    }

    fn build_inputs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.subscriptions.clear();
        self.inputs = fields(self.form.kind())
            .iter()
            .map(|spec| {
                let value = self.form.value(spec.id).to_owned();
                let theme = self.theme;
                let input = cx.new(|cx| TextField::new(&value, spec.placeholder, theme, cx));
                (spec.id, input)
            })
            .collect();
        for index in 0..self.inputs.len() {
            let input = self.inputs[index].1.clone();
            let subscription =
                cx.subscribe_in(&input, window, move |this, _, event, window, cx| {
                    this.on_field(index, event, window, cx);
                });
            self.subscriptions.push(subscription);
        }
    }

    fn on_field(
        &mut self,
        index: usize,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Changed => {
                if self.error.is_some() {
                    self.error = None;
                    cx.notify();
                }
            }
            TextFieldEvent::Submit => self.save(window, cx),
            TextFieldEvent::Cancel => cx.emit(ProfileEditorEvent::Cancelled),
            TextFieldEvent::Next { back } => {
                let count = self.inputs.len();
                let next = if *back {
                    (index + count - 1) % count
                } else {
                    (index + 1) % count
                };
                self.focus_field(next, window, cx);
            }
        }
    }

    fn focus_field(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if let Some((_, input)) = self.inputs.get(index) {
            window.focus(&input.read(cx).focus_handle());
        }
    }

    fn sync(&mut self, cx: &mut Context<Self>) {
        for (id, input) in &self.inputs {
            self.form.set(*id, input.read(cx).text());
        }
    }

    fn set_kind(&mut self, kind: ProfileKind, window: &mut Window, cx: &mut Context<Self>) {
        if kind == self.form.kind() {
            return;
        }
        self.sync(cx);
        self.form.set_kind(kind);
        self.error = None;
        self.build_inputs(window, cx);
        self.focus_field(0, window, cx);
        cx.notify();
    }

    fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.sync(cx);
        match self.form.build(&self.config) {
            Ok(profile) => cx.emit(ProfileEditorEvent::Saved(Box::new(profile))),
            Err(error) => {
                self.error = Some(error);
                if let Some(index) = self.inputs.iter().position(|(id, _)| *id == error.field()) {
                    self.focus_field(index, window, cx);
                }
                cx.notify();
            }
        }
    }

    fn button(
        &self,
        id: &'static str,
        label: &'static str,
        primary: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        div()
            .id(id)
            .px_3()
            .py_1()
            .rounded(px(3.0))
            .cursor_pointer()
            .when(primary, |button| {
                button
                    .bg(rgb(theme.accent))
                    .text_color(rgb(theme.background))
            })
            .when(!primary, |button| {
                button
                    .border_1()
                    .border_color(gpui::Hsla::from(rgb(theme.muted)).opacity(0.4))
                    .text_color(rgb(theme.foreground))
            })
            .child(label)
    }
}

impl Render for ProfileEditor {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let title = if self.form.is_new() {
            "New profile"
        } else {
            "Edit profile"
        };
        let mut kinds = div().flex().gap_1();
        for (index, kind) in ProfileKind::ALL.into_iter().enumerate() {
            let selected = kind == self.form.kind();
            kinds = kinds.child(
                div()
                    .id(("profile-kind", index))
                    .px_2()
                    .py_1()
                    .rounded(px(3.0))
                    .cursor_pointer()
                    .text_size(px(12.0))
                    .when(selected, |item| {
                        item.bg(rgb(theme.selection_bg))
                            .text_color(rgb(theme.selection_fg))
                    })
                    .when(!selected, |item| item.text_color(rgb(theme.muted)))
                    .child(kind.label())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.set_kind(kind, window, cx);
                    })),
            );
        }
        let mut form = div().flex().flex_col().gap_2();
        for (spec, (_, input)) in fields(self.form.kind()).iter().zip(&self.inputs) {
            form = form.child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(4.0))
                    .child(
                        div()
                            .text_size(px(12.0))
                            .text_color(rgb(theme.muted))
                            .child(spec.label),
                    )
                    .child(input.clone()),
            );
        }
        let card = div()
            .id("profile-editor")
            .occlude()
            .w(px(540.0))
            .max_h_full()
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .rounded(px(4.0))
            .bg(rgb(theme.panel))
            .border_1()
            .border_color(gpui::Hsla::from(rgb(theme.muted)).opacity(0.25))
            .child(
                div()
                    .text_size(px(16.0))
                    .text_color(rgb(theme.foreground))
                    .child(title),
            )
            .child(kinds)
            .child(form)
            .children(self.error.map(|error| {
                div()
                    .text_color(rgb(theme.ansi[1]))
                    .child(error.to_string())
            }))
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        self.button("profile-cancel", "Cancel", false)
                            .on_click(cx.listener(|_, _, _, cx| {
                                cx.emit(ProfileEditorEvent::Cancelled);
                            })),
                    )
                    .child(
                        self.button("profile-save", "Save", true)
                            .on_click(cx.listener(|this, _, window, cx| this.save(window, cx))),
                    ),
            );
        // A modal over the settings page, as Tabby's profile editor dialog.
        div()
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .p_4()
            .bg(gpui::Hsla::from(rgb(0x00_00_00)).opacity(0.5))
            .child(card)
    }
}
