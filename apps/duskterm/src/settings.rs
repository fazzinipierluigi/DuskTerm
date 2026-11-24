//! The settings overlay.

use crate::icons;
use crate::keys::to_chord;
use crate::profile_editor::{ProfileEditor, ProfileEditorEvent};
use crate::settings_model::{SECTIONS, Section, bindable_actions, binding_text, fields};
use dt_config::Config;
use dt_core::commands::action;
use dt_core::profile_form::{self, ProfileForm, ProfileKind};
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    div, font, prelude::FluentBuilder, px, rgb, svg,
};

const VISIBLE_ROWS: usize = 15;

/// What the settings overlay asks of the workspace.
#[derive(Clone, Debug)]
pub enum SettingsEvent {
    Close,
    Changed(Box<Config>),
    PickScheme,
    OpenConfig,
    ToggleModule(String),
    /// Opens a tab with this profile, as the Run button of Tabby's profile list.
    RunProfile(String),
    #[cfg(feature = "vault")]
    Vault(crate::vault::VaultAction),
}

/// One line of the Modules page.
#[derive(Clone, Debug)]
pub struct ModuleRow {
    pub id: String,
    pub name: String,
    pub state: String,
}

/// Keyboard-driven settings.
pub struct Settings {
    config: Config,
    theme: Theme,
    section: usize,
    row: usize,
    recording: Option<&'static str>,
    pub(crate) status: Option<String>,
    path: String,
    modules: Vec<ModuleRow>,
    #[cfg(feature = "vault")]
    vault: Vec<crate::vault::VaultRow>,
    focus: FocusHandle,
    editor: Option<(Entity<ProfileEditor>, Subscription)>,
    /// The profile whose Delete button was pressed once; a second press deletes it.
    confirm_delete: Option<String>,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Settings {
    pub fn new(
        config: Config,
        theme: Theme,
        path: String,
        modules: Vec<ModuleRow>,
        status: Option<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        Self {
            config,
            theme,
            section: 0,
            row: 0,
            recording: None,
            status,
            path,
            modules,
            #[cfg(feature = "vault")]
            vault: Vec::new(),
            focus: cx.focus_handle(),
            editor: None,
            confirm_delete: None,
        }
    }

    /// Shows the current state of the vault.
    #[cfg(feature = "vault")]
    pub(crate) fn set_vault_rows(
        &mut self,
        rows: Vec<crate::vault::VaultRow>,
        cx: &mut Context<Self>,
    ) {
        self.vault = rows;
        cx.notify();
    }

    /// Shows one section, as Tabby opens settings at a given tab.
    pub(crate) fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        if let Some(index) = SECTIONS.iter().position(|candidate| *candidate == section) {
            self.section = index;
            self.row = 0;
            cx.notify();
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Shows a configuration that changed elsewhere.
    pub(crate) fn sync(
        &mut self,
        config: Config,
        theme: Theme,
        modules: Vec<ModuleRow>,
        status: Option<String>,
        cx: &mut Context<Self>,
    ) {
        self.config = config;
        self.theme = theme;
        self.modules = modules;
        self.status = status;
        cx.notify();
    }

    fn current(&self) -> Section {
        SECTIONS[self.section.min(SECTIONS.len() - 1)]
    }

    fn rows(&self) -> Vec<(String, String)> {
        match self.current() {
            Section::ColorScheme => vec![(
                "Scheme".to_owned(),
                self.config.appearance.color_scheme.clone(),
            )],
            Section::Hotkeys => bindable_actions()
                .map(|entry| {
                    let value = if self.recording == Some(entry.id) {
                        "Press keys".to_owned()
                    } else {
                        binding_text(&self.config, entry)
                    };
                    (entry.title.to_owned(), value)
                })
                .collect(),
            Section::Profiles => std::iter::once(("New profile".to_owned(), String::new()))
                .chain(
                    self.config
                        .profiles
                        .iter()
                        .map(|profile| (profile.name.clone(), profile_form::describe(profile))),
                )
                .collect(),
            Section::Modules => self
                .modules
                .iter()
                .map(|module| (module.name.clone(), module.state.clone()))
                .collect(),
            Section::ConfigFile => vec![("File".to_owned(), self.path.clone())],
            #[cfg(feature = "vault")]
            Section::Vault => self
                .vault
                .iter()
                .map(|row| (row.label.clone(), row.value.clone()))
                .collect(),
            section => fields(section)
                .iter()
                .map(|field| (field.label.to_owned(), (field.value)(&self.config)))
                .collect(),
        }
    }

    fn change(&mut self, step: i32, window: &mut Window, cx: &mut Context<Self>) {
        match self.current() {
            Section::Profiles => {
                let form = match self.row.checked_sub(1) {
                    None => ProfileForm::new(ProfileKind::Ssh),
                    Some(index) => match self.config.profiles.get(index) {
                        Some(profile) => ProfileForm::edit(profile),
                        None => return,
                    },
                };
                self.open_editor(form, window, cx);
            }
            Section::ColorScheme => cx.emit(SettingsEvent::PickScheme),
            Section::ConfigFile => cx.emit(SettingsEvent::OpenConfig),
            Section::Modules => {
                if let Some(module) = self.modules.get(self.row) {
                    cx.emit(SettingsEvent::ToggleModule(module.id.clone()));
                }
            }
            #[cfg(feature = "vault")]
            Section::Vault => {
                if let Some(action) = self.vault.get(self.row).and_then(|row| row.action.clone()) {
                    cx.emit(SettingsEvent::Vault(action));
                }
            }
            Section::Hotkeys => {
                self.recording = bindable_actions().nth(self.row).map(|entry| entry.id);
            }
            section => {
                if let Some(field) = fields(section).get(self.row) {
                    (field.change)(&mut self.config, step);
                    cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
                }
            }
        }
    }

    fn record(&mut self, id: &'static str, event: &KeyDownEvent, cx: &mut Context<Self>) {
        self.recording = None;
        if event.keystroke.key == "escape" || action(id).is_none() {
            return;
        }
        self.config
            .hotkeys
            .insert(id.to_owned(), vec![to_chord(&event.keystroke).to_text()]);
        cx.emit(SettingsEvent::Changed(Box::new(self.config.clone())));
    }

    fn open_editor(&mut self, form: ProfileForm, window: &mut Window, cx: &mut Context<Self>) {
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
    fn delete_profile(&mut self, id: &str, cx: &mut Context<Self>) {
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
    fn render_profiles(&self, cx: &mut Context<Self>) -> gpui::Div {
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

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keys the editor's fields did not use stay in the editor.
        if self.editor.is_some() {
            return;
        }
        cx.stop_propagation();
        if let Some(id) = self.recording {
            self.record(id, event, cx);
            cx.notify();
            return;
        }
        let count = self.rows().len();
        let shift = event.keystroke.modifiers.shift;
        match event.keystroke.key.as_str() {
            "escape" => cx.emit(SettingsEvent::Close),
            "up" if count > 0 => self.row = (self.row + count - 1) % count,
            "down" if count > 0 => self.row = (self.row + 1) % count,
            "tab" => {
                let len = SECTIONS.len();
                self.section = if shift {
                    (self.section + len - 1) % len
                } else {
                    (self.section + 1) % len
                };
                self.row = 0;
            }
            "delete" if self.current() == Section::Profiles => {
                if let Some(id) = self
                    .row
                    .checked_sub(1)
                    .and_then(|index| self.config.profiles.get(index))
                    .map(|profile| profile.id.clone())
                {
                    self.delete_profile(&id, cx);
                }
            }
            "enter" | "right" | "space" => self.change(1, window, cx),
            "left" => self.change(-1, window, cx),
            _ => {}
        }
        cx.notify();
    }
}

impl Render for Settings {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let mut nav = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(210.0))
            .py_2()
            .bg(rgb(theme.background));
        for (index, section) in SECTIONS.iter().enumerate() {
            let mut item = div()
                .id(("settings-section", index))
                .px_3()
                .py_1()
                .cursor_pointer()
                .text_color(rgb(theme.muted))
                .child(section.title())
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.section = index;
                    this.row = 0;
                    this.recording = None;
                    cx.notify();
                }));
            if index == self.section {
                item = item
                    .bg(rgb(theme.selection_bg))
                    .text_color(rgb(theme.selection_fg));
            }
            nav = nav.child(item);
        }
        let rows = self.rows();
        let first = self.row.saturating_sub(VISIBLE_ROWS - 1);
        let mut list = div().flex().flex_col();
        for (index, (label, value)) in rows.into_iter().enumerate().skip(first).take(VISIBLE_ROWS) {
            let mut row = div()
                .id(("settings-row", index))
                .flex()
                .justify_between()
                .gap_4()
                .px_3()
                .py_1()
                .cursor_pointer()
                .text_color(rgb(theme.foreground))
                .child(label)
                .child(div().text_color(rgb(theme.accent)).child(value))
                .on_click(cx.listener(move |this, _, window, cx| {
                    this.row = index;
                    this.change(1, window, cx);
                    cx.notify();
                }));
            if index == self.row {
                row = row
                    .bg(rgb(theme.selection_bg))
                    .text_color(rgb(theme.selection_fg));
            }
            list = list.child(row);
        }
        let current = self.current();
        let body = div()
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .gap_2()
            .p_3()
            .child(
                div()
                    .text_size(px(18.0))
                    .text_color(rgb(theme.foreground))
                    .child(current.title()),
            )
            .children(
                current
                    .note()
                    .map(|note| div().text_color(rgb(theme.muted)).child(note)),
            )
            .children(
                self.status
                    .clone()
                    .map(|status| div().text_color(rgb(theme.ansi[1])).child(status)),
            )
            .child(if current == Section::Profiles {
                self.render_profiles(cx)
            } else {
                list
            });
        // A tab page, as Tabby's settings tab: navigation on the left, the section on the right.
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(rgb(theme.background))
            .font(font(FONT_FAMILY))
            .text_size(px(14.0))
            .child(nav.bg(rgb(theme.chrome)))
            .child(body)
            .children(self.editor.as_ref().map(|(editor, _)| editor.clone()))
    }
}
