//! The settings tab, as Tabby's: a sidebar of pages and the page's `form-line` rows.

mod sections;

use crate::group_editor::GroupEditor;
use crate::keys::to_chord;
use crate::message_box::MessageBox;
use crate::profile_editor::ProfileEditor;
use crate::profiles_page::BuiltinProfile;
use crate::selector::Selector;
use crate::settings_model::{
    Field, Kind, PROFILES_ADVANCED, SECTIONS, Section, bindable_actions, binding_text, fields,
    step_row,
};
use crate::text_field::TextField;
use dt_config::Config;
use dt_core::commands::action;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    div, font, prelude::FluentBuilder, px, rgb, svg,
};

/// What the settings overlay asks of the workspace.
#[derive(Clone, Debug)]
pub enum SettingsEvent {
    Close,
    Changed(Box<Config>),
    OpenConfig,
    ToggleModule(String),
    /// Opens a tab with this profile, as the Run button of Tabby's profile list.
    RunProfile(String),
    /// Groups collapsed in the profiles page, kept in the local state.
    Collapsed(Vec<String>),
    /// The profile editor's Set password and Forget.
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    SetSshPassword(crate::profile_editor::PasswordTarget),
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    ForgetSshPassword(crate::profile_editor::PasswordTarget),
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
    /// Profiles & connections: the Profiles (0) or Advanced (1) tab.
    profiles_tab: usize,
    filter: Entity<TextField>,
    _filter_events: Subscription,
    builtin: Vec<BuiltinProfile>,
    collapsed: Vec<String>,
    page_menu: Option<sections::PageMenu>,
    message: Option<(Entity<MessageBox>, Subscription)>,
    group_editor: Option<(Entity<GroupEditor>, Subscription)>,
    base_selector: Option<(Entity<Selector>, Subscription)>,
    /// The field whose dropdown is open, and the highlighted choice in it.
    open_choice: Option<usize>,
    menu_index: usize,
    /// Color scheme: the Dark mode (0) or Light mode (1) list, and its search.
    scheme_tab: usize,
    /// The font picker's download or loading state, shown under the Font row.
    font_status: Option<String>,
    scheme_filter: Entity<TextField>,
    _scheme_filter_events: Subscription,
}

impl EventEmitter<SettingsEvent> for Settings {}

impl Settings {
    #[allow(
        clippy::too_many_arguments,
        reason = "the workspace state the page shows"
    )]
    pub(crate) fn new(
        config: Config,
        theme: Theme,
        path: String,
        modules: Vec<ModuleRow>,
        status: Option<String>,
        builtin: Vec<BuiltinProfile>,
        collapsed: Vec<String>,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| TextField::new("", "Filter", theme, cx));
        let filter_events = cx.subscribe(&filter, |this: &mut Self, _, _, cx| {
            this.dump(cx);
            cx.notify();
        });
        let scheme_filter = cx.new(|cx| TextField::new("", "Search color schemes", theme, cx));
        let scheme_filter_events = cx.subscribe(&scheme_filter, |_: &mut Self, _, _, cx| {
            cx.notify();
        });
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
            profiles_tab: 0,
            filter,
            _filter_events: filter_events,
            builtin,
            collapsed,
            page_menu: None,
            message: None,
            group_editor: None,
            base_selector: None,
            open_choice: None,
            menu_index: 0,
            scheme_tab: 0,
            font_status: None,
            scheme_filter,
            _scheme_filter_events: scheme_filter_events,
        };
        settings.dump(cx);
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

    /// The open editor keeps the focus when the settings tab gets it back.
    pub(crate) fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.editor.as_ref().map_or_else(
            || self.focus.clone(),
            |(editor, _)| editor.read(cx).focus_handle(),
        )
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
        // The first row that is not one of Tabby's headings.
        let page = fields(self.current());
        self.row = if page
            .first()
            .is_some_and(|f| matches!(f.kind, Kind::Heading))
        {
            step_row(page, 0, 0, true)
        } else {
            0
        };
        self.recording = None;
        self.open_choice = None;
        self.page_menu = None;
        self.profiles_tab = 0;
        self.scheme_tab = self.default_scheme_tab();
    }

    /// The typed fields of the current page, including the Advanced tab of profiles.
    fn current_fields(&self) -> &'static [Field] {
        if self.current() == Section::Profiles {
            if self.profiles_tab == 1 {
                PROFILES_ADVANCED
            } else {
                &[]
            }
        } else {
            fields(self.current())
        }
    }

    /// Keyboard rows before the fields: Tabby's nav tabs on Profiles & connections.
    fn fields_offset(&self) -> usize {
        usize::from(self.current() == Section::Profiles)
    }

    fn current(&self) -> Section {
        SECTIONS[self.section.min(SECTIONS.len() - 1)]
    }

    /// Rows of the pages that are plain lists; field pages and Profiles have their own.
    fn rows(&self) -> Vec<(String, String)> {
        match self.current() {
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
        !self.current_fields().is_empty()
    }

    fn change(&mut self, step: i32, window: &mut Window, cx: &mut Context<Self>) {
        match self.current() {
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
                if let Some(index) = self.row.checked_sub(self.fields_offset()) {
                    self.activate_field(index, step, window, cx);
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

    /// Keys while a dropdown is open: Up and Down move, Enter picks, Escape closes.
    fn on_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let count = self
            .open_choice
            .and_then(|index| self.current_fields().get(index))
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
        // Keys the editors and boxes did not use stay with them.
        if self.editor.is_some()
            || self.message.is_some()
            || self.group_editor.is_some()
            || self.base_selector.is_some()
        {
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
            self.dump(cx);
            cx.notify();
            return;
        }
        if self.current() == Section::Profiles && self.on_profiles_key(key, window, cx) {
            self.dump(cx);
            cx.notify();
            return;
        }
        let count = if self.current() == Section::Profiles {
            if self.profiles_tab == 1 {
                1 + PROFILES_ADVANCED.len()
            } else {
                self.page_rows(cx).len()
            }
        } else {
            self.rows().len()
        };
        let shift = event.keystroke.modifiers.shift;
        let fields_page = self.has_fields();
        match key {
            "escape" => cx.emit(SettingsEvent::Close),
            "up" | "down" if fields_page => {
                let forward = key == "down";
                self.row = step_row(
                    self.current_fields(),
                    self.fields_offset(),
                    self.row,
                    forward,
                );
            }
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
            "enter" | "space" if fields_page && self.row >= self.fields_offset() => {
                let step = i32::from(key == "space");
                self.activate_field(self.row - self.fields_offset(), step, window, cx);
            }
            "right" | "left" if fields_page && self.row >= self.fields_offset() => {
                let step = if key == "left" { -1 } else { 1 };
                self.activate_field(self.row - self.fields_offset(), step, window, cx);
            }
            "enter" | "right" | "space" => self.change(1, window, cx),
            "left" => self.change(-1, window, cx),
            _ => {}
        }
        self.dump(cx);
        cx.notify();
    }

    /// Writes the sidebar, the page and the row to `DUSKTERM_TEST_DUMP` for real-key flows.
    fn dump(&self, cx: &gpui::App) {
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
        let field = self
            .row
            .checked_sub(self.fields_offset())
            .and_then(|index| self.current_fields().get(index));
        let page_row = (self.current() == Section::Profiles && self.profiles_tab == 0)
            .then(|| {
                self.page_rows(cx)
                    .get(self.row)
                    .map(|row| self.page_row_label(row))
            })
            .flatten();
        let row = match (page_row, field) {
            (Some(label), _) => label,
            (None, Some(field)) => field.title.to_owned(),
            (None, None) => self
                .rows()
                .get(self.row)
                .map_or_else(String::new, |row| row.0.clone()),
        };
        lines.push(format!("row={row}"));
        if let Some(status) = &self.font_status {
            lines.push(format!("font_status={status}"));
        }
        if self.base_selector.is_some() {
            lines.push("picker=open".to_owned());
        }
        if let Some((editor, _)) = &self.editor {
            lines.push(format!("editor_focus={}", editor.read(cx).focused_label()));
        }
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
                        this.dump(cx);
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
        } else if current == Section::ColorScheme {
            self.render_color_scheme(cx)
        } else if self.has_fields() {
            self.render_fields(self.current_fields(), cx)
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
            .child(crate::settings_ui::section_header(current.page_title(), theme).mt_0())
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
            .children(self.profile_overlays())
    }
}
