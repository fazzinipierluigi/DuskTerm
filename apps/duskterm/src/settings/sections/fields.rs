//! Pages made of typed fields (switches, dropdowns, numbers) and pages made of plain rows.

use super::super::{Settings, SettingsEvent};
use crate::settings_model::{
    Field, Kind, Picker, builtin_ui_theme_count, set_ui_theme, ui_theme_index, ui_theme_options,
};
use crate::settings_ui::{
    MenuEntry, any, form_line, number_input, radio_button, radio_group, select_button, select_menu,
    toggle, unsupported,
};
use dt_core::i18n::tr;
use gpui::{
    AnyElement, Context, Div, InteractiveElement, ParentElement, SharedString,
    StatefulInteractiveElement, Styled, Window, deferred, div, prelude::FluentBuilder, px, rgb,
};

impl Settings {
    /// Applies a key or click to a field: switches flip, numbers step, dropdowns open or pick.
    pub(in crate::settings) fn activate_field(
        &mut self,
        index: usize,
        step: i32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(field) = self.current_fields().get(index) else {
            return;
        };
        match &field.kind {
            Kind::Toggle { get, set } => {
                let on = get(&self.config);
                set(&mut self.config, !on);
            }
            Kind::Number { step: change, .. } => change(&mut self.config, step),
            Kind::Unsupported(_) | Kind::Heading => return,
            Kind::Picker { picker, .. } => {
                let picker = *picker;
                self.open_picker(picker, window, cx);
                return;
            }
            Kind::Radio { options, get, set } => {
                // Enter and Right pick the next button, Left the previous one.
                let count = options.len();
                let current = get(&self.config);
                let next = if step < 0 {
                    (current + count - 1) % count
                } else {
                    (current + 1) % count
                };
                set(&mut self.config, next);
            }
            Kind::Choice { .. } | Kind::UiTheme(_) => {
                let (labels, current) = self.choice_labels(&field.kind);
                if step == 0 {
                    // Enter or a click opens the dropdown, as a select does.
                    self.open_choice = Some(index);
                    self.menu_index = current;
                    cx.notify();
                    return;
                }
                let count = labels.len().max(1);
                let next = if step < 0 {
                    (current + count - 1) % count
                } else {
                    (current + 1) % count
                };
                self.set_choice(&field.kind, next);
            }
        }
        cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        cx.notify();
    }

    /// Picks one button of a radio group, as a click does.
    pub(in crate::settings) fn pick_radio(
        &mut self,
        index: usize,
        choice: usize,
        cx: &mut Context<Self>,
    ) {
        self.row = index + self.fields_offset();
        if let Some(Kind::Radio { set, .. }) = self.current_fields().get(index).map(|f| &f.kind) {
            set(&mut self.config, choice);
            cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        }
        cx.notify();
    }

    /// Picks a choice of the open dropdown.
    pub(in crate::settings) fn pick_choice(&mut self, choice: usize, cx: &mut Context<Self>) {
        let Some(index) = self.open_choice.take() else {
            return;
        };
        if let Some(field) = self.current_fields().get(index)
            && matches!(field.kind, Kind::Choice { .. } | Kind::UiTheme(_))
        {
            self.set_choice(&field.kind, choice);
            cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
        }
        cx.notify();
    }

    /// The labels of a dropdown, translated, and the chosen one. Custom theme names are shown
    /// as written. Empty for a field that is not a dropdown.
    pub(in crate::settings) fn choice_labels(&self, kind: &Kind) -> (Vec<String>, usize) {
        match kind {
            Kind::Choice { options, get, .. } => (
                options.iter().map(|label| tr(label).to_owned()).collect(),
                get(&self.config),
            ),
            Kind::UiTheme(slot) => {
                let options = ui_theme_options(*slot, &self.ui_themes);
                let builtin = builtin_ui_theme_count(*slot);
                let labels = options
                    .iter()
                    .enumerate()
                    .map(|(choice, name)| if choice < builtin { tr(name) } else { name }.to_owned())
                    .collect();
                (labels, ui_theme_index(&self.config, *slot, &options))
            }
            _ => (Vec::new(), 0),
        }
    }

    /// Chooses entry `choice` of a dropdown.
    fn set_choice(&mut self, kind: &Kind, choice: usize) {
        match kind {
            Kind::Choice { set, .. } => set(&mut self.config, choice),
            Kind::UiTheme(slot) => {
                let names = self.ui_themes.clone();
                set_ui_theme(
                    &mut self.config,
                    *slot,
                    &ui_theme_options(*slot, &names),
                    choice,
                );
            }
            _ => {}
        }
    }

    #[allow(clippy::too_many_lines, reason = "one arm per kind of control")]
    pub(in crate::settings) fn render_fields(
        &self,
        fields: &'static [Field],
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let mut list = div().flex().flex_col();
        for (index, field) in fields.iter().enumerate() {
            if matches!(field.kind, Kind::Heading) {
                list = list.child(
                    crate::settings_ui::section_header(tr(field.title), theme)
                        .when(index > 0, gpui::Styled::mt_4),
                );
                continue;
            }
            // Rows before the fields (such as Tabby's nav tabs) shift the keyboard row.
            let selected = index + self.fields_offset() == self.row;
            let description = match &field.kind {
                Kind::Unsupported(_) => Some(unsupported(field.description)),
                Kind::Picker {
                    picker: Picker::Font,
                    ..
                } if self.font_status.is_some() => self.font_status.clone().map(SharedString::from),
                #[cfg(feature = "updater")]
                Kind::Picker {
                    picker: Picker::UpdateChannel,
                    ..
                } => Some(SharedString::from(
                    crate::settings_model::channel_description(
                        &self.config,
                        dt_mod_updater::current_version(),
                    ),
                )),
                #[cfg(feature = "updater")]
                Kind::Picker {
                    picker: Picker::UpdateCheck,
                    ..
                } => Some(SharedString::from(crate::settings_model::last_check_text(
                    &self.config,
                ))),
                #[cfg(feature = "harness")]
                Kind::Picker {
                    picker: Picker::Harness(harness),
                    ..
                } => Some(SharedString::from(
                    self.harness_state(*harness)
                        .unwrap_or_else(|| tr("Checking…").to_owned()),
                )),
                _ => field.description.map(|text| SharedString::from(tr(text))),
            };
            let control: AnyElement = match &field.kind {
                Kind::Heading => continue,
                Kind::Unsupported(_) => {
                    any(select_button(("unsupported", index), "—", false, theme))
                }
                Kind::Radio { options, get, .. } => {
                    let current = get(&self.config);
                    let buttons = options
                        .iter()
                        .enumerate()
                        .map(|(choice, label)| {
                            radio_button(
                                ("radio", index * 16 + choice),
                                tr(label),
                                None,
                                choice == current,
                                true,
                                theme,
                            )
                            .on_click(cx.listener(
                                move |this, _, _, cx| {
                                    this.pick_radio(index, choice, cx);
                                },
                            ))
                        })
                        .collect();
                    any(radio_group(buttons))
                }
                Kind::Toggle { get, .. } => {
                    any(
                        toggle(("toggle", index), get(&self.config), true, theme).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.row = index + this.fields_offset();
                                this.activate_field(index, 1, window, cx);
                            }),
                        ),
                    )
                }
                Kind::Number { get, .. } => any(number_input(
                    get(&self.config),
                    true,
                    theme,
                    div()
                        .id(("minus", index))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.row = index + this.fields_offset();
                            this.activate_field(index, -1, window, cx);
                        })),
                    div()
                        .id(("plus", index))
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.row = index + this.fields_offset();
                            this.activate_field(index, 1, window, cx);
                        })),
                )),
                Kind::Picker { get, .. } => {
                    any(
                        select_button(("picker", index), get(&self.config), true, theme).on_click(
                            cx.listener(move |this, _, window, cx| {
                                this.row = index + this.fields_offset();
                                this.activate_field(index, 0, window, cx);
                            }),
                        ),
                    )
                }
                Kind::Choice { .. } | Kind::UiTheme(_) => {
                    let (labels, current) = self.choice_labels(&field.kind);
                    let label = labels.get(current).cloned().unwrap_or_default();
                    let button = select_button(("select", index), label, true, theme).on_click(
                        cx.listener(move |this, _, window, cx| {
                            this.row = index + this.fields_offset();
                            if this.open_choice == Some(index) {
                                this.open_choice = None;
                                cx.notify();
                            } else {
                                this.activate_field(index, 0, window, cx);
                            }
                        }),
                    );
                    let open = self.open_choice == Some(index);
                    let menu = open.then(|| {
                        let entries = labels
                            .into_iter()
                            .enumerate()
                            .map(|(choice, label)| MenuEntry::Choice {
                                label: SharedString::from(label),
                                selected: choice == current,
                                highlighted: choice == self.menu_index,
                            })
                            .collect();
                        let menu = select_menu(entries, theme, |choice, row| {
                            row.on_click(cx.listener(move |this, _, _, cx| {
                                this.pick_choice(choice, cx);
                            }))
                        });
                        deferred(
                            div()
                                .absolute()
                                .top(px(34.0))
                                .right_0()
                                .occlude()
                                .child(menu),
                        )
                        .with_priority(1)
                    });
                    any(div().relative().child(button).children(menu))
                }
            };
            list = list.child(form_line(
                tr(field.title),
                description,
                control,
                selected,
                theme,
            ));
        }
        list
    }

    /// Pages that are a list of title and value rows (hotkeys, plugins, vault, config file).
    pub(in crate::settings) fn render_list(
        &self,
        rows: Vec<(String, String)>,
        cx: &mut Context<Self>,
    ) -> Div {
        let theme = self.theme;
        let mut list = div().flex().flex_col();
        for (index, (title, value)) in rows.into_iter().enumerate() {
            list = list.child(
                div()
                    .id(("settings-row", index))
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.row = index;
                        this.change(1, window, cx);
                        cx.notify();
                    }))
                    .child(form_line(
                        title,
                        None,
                        div().text_color(rgb(theme.accent)).child(value),
                        index == self.row,
                        theme,
                    )),
            );
        }
        list.when(false, |list| list)
    }
}
