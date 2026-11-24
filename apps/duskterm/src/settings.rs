//! The settings tab, as Tabby's: a sidebar of pages and the page's `form-line` rows.

mod sections;

use crate::keys::to_chord;
use crate::profile_editor::ProfileEditor;
use crate::settings_model::{Kind, SECTIONS, Section, bindable_actions, binding_text, fields};
use dt_config::Config;
use dt_core::commands::action;
use dt_core::profile_form::{self, ProfileForm, ProfileKind};
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window, div, font,
    prelude::FluentBuilder, px, rgb, svg,
};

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

/// The settings tab.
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
    /// The field whose dropdown is open, and the highlighted choice in it.
    open_choice: Option<usize>,
    menu_index: usize,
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
        let settings = Self {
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
            open_choice: None,
            menu_index: 0,
        };
        settings.dump();
        settings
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
            self.select_section(index);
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

    fn select_section(&mut self, index: usize) {
        self.section = index;
        self.row = 0;
        self.recording = None;
        self.open_choice = None;
    }

    fn current(&self) -> Section {
        SECTIONS[self.section.min(SECTIONS.len() - 1)]
    }

    /// Rows of the pages that are plain lists; field pages and Profiles have their own.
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
            Section::Plugins => self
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
                .map(|field| (field.title.to_owned(), String::new()))
                .collect(),
        }
    }

    fn has_fields(&self) -> bool {
        !fields(self.current()).is_empty()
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
            Section::Plugins => {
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
            _ => {
                let _ = window;
                self.activate_field(self.row, step, cx);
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

    /// Keys while a dropdown is open: Up and Down move, Enter picks, Escape closes.
    fn on_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let count = self
            .open_choice
            .and_then(|index| fields(self.current()).get(index))
            .map_or(0, |field| match &field.kind {
                Kind::Choice { options, .. } => options.len(),
                _ => 0,
            });
        match key {
            "up" if count > 0 => self.menu_index = (self.menu_index + count - 1) % count,
            "down" if count > 0 => self.menu_index = (self.menu_index + 1) % count,
            "enter" | "space" => self.pick_choice(self.menu_index, cx),
            "escape" => self.open_choice = None,
            _ => {}
        }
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
        let key = event.keystroke.key.as_str();
        if self.open_choice.is_some() {
            self.on_menu_key(key, cx);
            self.dump();
            cx.notify();
            return;
        }
        let count = self.rows().len() + usize::from(self.current() == Section::Profiles);
        let shift = event.keystroke.modifiers.shift;
        let fields_page = self.has_fields();
        match key {
            "escape" => cx.emit(SettingsEvent::Close),
            "up" if count > 0 => self.row = (self.row + count - 1) % count,
            "down" if count > 0 => self.row = (self.row + 1) % count,
            "tab" => {
                let len = SECTIONS.len();
                let next = if shift {
                    (self.section + len - 1) % len
                } else {
                    (self.section + 1) % len
                };
                self.select_section(next);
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
            "enter" if fields_page => self.activate_field(self.row, 0, cx),
            "space" if fields_page => self.activate_field(self.row, 1, cx),
            "enter" | "right" | "space" => self.change(1, window, cx),
            "left" => self.change(-1, window, cx),
            _ => {}
        }
        self.dump();
        cx.notify();
    }

    /// Writes the sidebar, the page and the row to `DUSKTERM_TEST_DUMP` for real-key flows.
    fn dump(&self) {
        let Some(path) = std::env::var_os("DUSKTERM_TEST_DUMP") else {
            return;
        };
        let mut lines = Vec::new();
        let mut separated = false;
        for section in SECTIONS {
            if section != Section::Application && !section.prioritized() && !separated {
                lines.push("|".to_owned());
                separated = true;
            }
            lines.push(section.title().to_owned());
        }
        lines.push(format!("selected={}", self.current().title()));
        let row = match fields(self.current()).get(self.row) {
            Some(field) => field.title.to_owned(),
            None => self
                .rows()
                .get(self.row)
                .map_or_else(String::new, |row| row.0.clone()),
        };
        lines.push(format!("row={row}"));
        let _ = std::fs::write(path, lines.join("\n"));
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        // Tabby's `.nav`: 222 px wide, 20 px by 10 px of padding, a gap after the prioritized pages.
        let mut nav = div()
            .flex()
            .flex_col()
            .flex_none()
            .w(px(222.0))
            .px(px(10.0))
            .py(px(20.0))
            .gap(px(2.0));
        let mut separated = false;
        for (index, section) in SECTIONS.iter().enumerate() {
            if *section != Section::Application && !section.prioritized() && !separated {
                nav = nav.child(div().h(px(16.0)));
                separated = true;
            }
            let active = index == self.section;
            nav = nav.child(
                div()
                    .id(("settings-section", index))
                    .flex()
                    .items_center()
                    .gap_2()
                    .px_3()
                    .py(px(7.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .text_color(rgb(if active {
                        theme.selection_fg
                    } else {
                        theme.foreground
                    }))
                    .when(active, |item| item.bg(rgb(theme.selection_bg)))
                    .when(!active, |item| {
                        item.hover(|item| {
                            item.bg(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.06))
                        })
                    })
                    .child(
                        svg()
                            .path(section.icon())
                            .flex_none()
                            .size(px(16.0))
                            .text_color(rgb(if active {
                                theme.selection_fg
                            } else {
                                theme.foreground
                            })),
                    )
                    .child(section.title())
                    .on_click(cx.listener(move |this, _, _, cx| {
                        this.select_section(index);
                        this.dump();
                        cx.notify();
                    })),
            );
        }
        nav
    }
}

impl Render for Settings {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let current = self.current();
        let content = if current == Section::Profiles {
            self.render_profiles(cx)
        } else if self.has_fields() {
            self.render_fields(current, cx)
        } else {
            let rows = self.rows();
            self.render_list(rows, cx)
        };
        // Tabby's `.tab-content`: 20 px top padding, 30 px on the sides, scrolling.
        let body = div()
            .id("settings-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .py(px(20.0))
            .px(px(30.0))
            .child(crate::settings_ui::section_header(current.title(), theme).mt_0())
            .children(current.note().map(|note| {
                div()
                    .mb_2()
                    .text_color(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.5))
                    .child(note)
            }))
            .children(
                self.status
                    .clone()
                    .map(|status| div().mb_2().text_color(rgb(theme.ansi[1])).child(status)),
            )
            .child(crate::settings_ui::content_box(content));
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
            .child(self.render_sidebar(cx))
            .child(body)
            .children(self.editor.as_ref().map(|(editor, _)| editor.clone()))
    }
}
