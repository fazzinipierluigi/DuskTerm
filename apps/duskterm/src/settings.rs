//! The settings overlay.

use crate::keys::to_chord;
use crate::settings_model::{SECTIONS, Section, bindable_actions, binding_text, fields};
use dt_config::Config;
use dt_core::commands::action;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, font, px, rgb,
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
            Section::Profiles => self
                .config
                .profiles
                .iter()
                .map(|profile| (profile.name.clone(), profile.command.clone()))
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

    fn change(&mut self, step: i32, cx: &mut Context<Self>) {
        match self.current() {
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

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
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
            "enter" | "right" | "space" => self.change(1, cx),
            "left" => self.change(-1, cx),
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
                .on_click(cx.listener(move |this, _, _, cx| {
                    this.row = index;
                    this.change(1, cx);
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
            .child(list);
        // A tab page, as Tabby's settings tab: navigation on the left, the section on the right.
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(rgb(theme.background))
            .font(font(FONT_FAMILY))
            .text_size(px(14.0))
            .child(nav.bg(rgb(theme.chrome)))
            .child(body)
    }
}
