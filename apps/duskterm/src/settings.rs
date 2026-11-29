//! The settings tab, as Tabby's: a sidebar of pages and the page's `form-line` rows.

mod preview;
mod sections;

use crate::group_editor::GroupEditor;
use crate::message_box::MessageBox;
use crate::profile_editor::ProfileEditor;
use crate::profiles_page::BuiltinProfile;
use crate::selector::Selector;
use crate::settings_model::{
    Field, Kind, PROFILES_ADVANCED, SECTIONS, Section, binding_text, fields, step_row,
};
use crate::text_area::{TextArea, TextAreaEvent};
use crate::text_field::TextField;
use dt_config::Config;
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, InteractiveElement, IntoElement,
    KeyDownEvent, ParentElement, Render, StatefulInteractiveElement, Styled, Subscription, Window,
    div, font, prelude::FluentBuilder, px, rgb, svg,
};

/// Tabby's `.nav` width, kept at every window width as Tabby does: its settings tab has no
/// breakpoint, the sidebar scrolls on its own and the page takes what is left.
const SIDEBAR_WIDTH: f32 = 222.0;

/// What the settings overlay asks of the workspace.
#[derive(Clone, Debug)]
pub enum SettingsEvent {
    Close,
    Changed(Box<Config>),
    /// The theme editor's draft, shown by the whole window while it is edited; `None` when the
    /// editor closes.
    PreviewTheme(Option<Box<dt_core::ui_themes::ThemeDraft>>),
    /// A theme file was written or removed: read the theme files again, then apply the
    /// configuration, whose theme selection may have changed.
    ThemesChanged(Box<Config>),
    /// Config file: "Save and apply" with the editor's text, already checked.
    SaveConfigText(String),
    ToggleModule(String),
    /// Application page: preview an import of Tabby's configuration.
    #[cfg_attr(not(feature = "tabby-import"), allow(dead_code))]
    ImportTabby,
    /// Config sync: run now, and ask for the token or the passphrase.
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncNow,
    /// Config sync: list the snapshots taken before each download, to restore one.
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SyncRestore,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SetSyncToken,
    #[cfg_attr(not(feature = "sync"), allow(dead_code))]
    SetSyncPassphrase,
    /// The Application page's "Check for updates".
    #[cfg_attr(not(feature = "updater"), allow(dead_code))]
    CheckForUpdates,
    /// The AI page's "API key" row: ask for the key and store it.
    #[cfg_attr(not(feature = "ai"), allow(dead_code))]
    SetAiKey,
    /// Opens a tab with this profile, as the Run button of Tabby's profile list.
    RunProfile(String),
    /// Plugins, Available: fetch the plugin at this URL and ref (empty for the latest tag).
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    InstallPlugin {
        url: String,
        reference: String,
    },
    /// Plugins, Installed: a row's Update, Uninstall and Permissions, by directory name.
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    UpdatePlugin(String),
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    UninstallPlugin(String),
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    PluginPermissions(String),
    /// Stops the plugin fetch in progress.
    #[cfg_attr(not(feature = "wasm"), allow(dead_code))]
    CancelPluginJob,
    /// Groups collapsed in the profiles page, kept in the local state.
    Collapsed(Vec<String>),
    /// The profile editor's Set password and Forget.
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    SetSshPassword(crate::profile_editor::PasswordTarget),
    #[cfg_attr(not(feature = "ssh"), allow(dead_code))]
    ForgetSshPassword(crate::profile_editor::PasswordTarget),
    #[cfg(feature = "vault")]
    Vault(crate::vault::VaultAction),
    /// AI harnesses: list the actions on this harness, with the page's survey.
    #[cfg(feature = "harness")]
    HarnessActions(String, Vec<crate::harness::Found>),
}

/// One line of the Modules page.
#[derive(Clone, Debug)]
pub struct ModuleRow {
    pub id: String,
    pub name: String,
    pub description: String,
    pub state: String,
    pub enabled: bool,
    /// A third-party plugin's row: what its buttons act on. `None` for a built-in module.
    pub plugin: Option<PluginActions>,
}

/// What the Plugins page offers on a third-party plugin's row.
#[derive(Clone, Debug, Default)]
pub struct PluginActions {
    /// The plugin's directory name, what Update, Uninstall and Permissions act on.
    pub dir: String,
    /// Installed from a repository: Update is offered.
    pub updatable: bool,
    /// The manifest reads: Enable, Disable and Permissions are offered.
    pub loadable: bool,
}

/// The plugin installer's state on the Plugins page: a fetch in progress, and the last result.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PluginStatus {
    /// What is being fetched, shown beside the spinner with Cancel.
    pub busy: Option<String>,
    /// The last error or result, already translated.
    pub notice: Option<String>,
    /// The notice is an error.
    pub error: bool,
}

/// The settings tab.
pub struct Settings {
    config: Config,
    theme: Theme,
    section: usize,
    row: usize,
    /// The action whose next key press is recorded, and the chip it replaces (`None` adds).
    recording: Option<(&'static str, Option<usize>)>,
    /// Chords pressed so far while recording, and the timer that ends the sequence.
    recorded: Vec<String>,
    record_task: Option<gpui::Task<()>>,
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
    /// Names of the custom UI themes, for the Theme dropdown.
    ui_themes: Vec<String>,
    /// The custom UI themes themselves, for the theme editor.
    custom_themes: Vec<dt_core::theme::UiTheme>,
    /// Window > Custom theme: the theme editor, while open.
    theme_editor: Option<(Entity<crate::theme_editor::ThemeEditor>, Subscription)>,
    menu_index: usize,
    /// Color scheme: the Dark mode (0) or Light mode (1) list, and its search.
    scheme_tab: usize,
    /// Quick commands or Highlight: an entry being added, question by question.
    add_chain: Option<sections::AddChain>,
    /// Tabby's terminal preview, created when a page that shows it first opens.
    preview: Option<preview::Preview>,
    /// The font picker's download or loading state, shown under the Font row.
    font_status: Option<String>,
    scheme_filter: Entity<TextField>,
    _scheme_filter_events: Subscription,
    hotkey_filter: Entity<TextField>,
    _hotkey_filter_events: Subscription,
    /// Plugins: Available (0) or Installed (1), and its search.
    plugins_tab: usize,
    /// Plugins, Available: the repository URL and ref fields, made when the tab first shows.
    plugin_install: Option<sections::InstallFields>,
    plugin_status: PluginStatus,
    /// The installer's URL field holds the keyboard: set when the Available tab opens, cleared
    /// by Escape in the field.
    install_focused: bool,
    plugin_filter: Entity<TextField>,
    _plugin_filter_events: Subscription,
    /// Config file: Tabby's editor, the text it last read from the file, and its check.
    config_editor: Entity<TextArea>,
    _config_editor_events: Subscription,
    config_loaded: String,
    /// The file used Windows line endings when last read.
    config_crlf: bool,
    config_check: Result<(), String>,
    /// The file is read again on the next frame: the page opened or the file changed.
    config_stale: bool,
    /// "Show defaults": the read-only defaults beside the editor, made when first shown.
    config_defaults: Option<Entity<TextArea>>,
    /// System stats: the bar editor, made when the page first shows, and what the bar shows.
    #[cfg(feature = "stats")]
    stats_editor: Option<(Entity<crate::stats_editor::StatsEditor>, Subscription)>,
    #[cfg(feature = "stats")]
    stats_data: crate::stats_bar::BarData,
    /// AI harnesses: what the page shows, read off the UI thread each time it opens; `None`
    /// until the survey answers.
    #[cfg(feature = "harness")]
    harness_rows: Option<Vec<crate::harness::Found>>,
    #[cfg(feature = "harness")]
    harness_task: Option<gpui::Task<()>>,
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
        let filter = cx.new(|cx| TextField::new("", tr("Filter"), theme, cx));
        let filter_events = cx.subscribe(&filter, |this: &mut Self, _, _, cx| {
            this.dump(cx);
            cx.notify();
        });
        let scheme_filter = cx.new(|cx| TextField::new("", tr("Search color schemes"), theme, cx));
        let scheme_filter_events = cx.subscribe(&scheme_filter, |_: &mut Self, _, _, cx| {
            cx.notify();
        });
        let hotkey_filter = cx.new(|cx| TextField::new("", tr("Search hotkeys"), theme, cx));
        let hotkey_filter_events = cx.subscribe(&hotkey_filter, |this: &mut Self, _, _, cx| {
            if this.current() == Section::Hotkeys {
                this.row = 0;
            }
            this.dump(cx);
            cx.notify();
        });
        let plugin_filter = cx.new(|cx| TextField::new("", tr("Search plugins"), theme, cx));
        let plugin_filter_events = cx.subscribe(&plugin_filter, |this: &mut Self, _, _, cx| {
            if this.current() == Section::Plugins {
                this.row = 0;
            }
            this.dump(cx);
            cx.notify();
        });
        let config_editor = cx.new(|cx| TextArea::new("", theme, cx));
        let config_editor_events = cx.subscribe(
            &config_editor,
            |this: &mut Self, editor, event, cx| match event {
                TextAreaEvent::Changed => {
                    this.config_check = dt_config::check_config_text(&editor.read(cx).text());
                    this.dump(cx);
                    cx.notify();
                }
                TextAreaEvent::Moved => this.dump(cx),
            },
        );
        let mut settings = Self {
            config,
            theme,
            section: 0,
            row: 0,
            recording: None,
            recorded: Vec::new(),
            record_task: None,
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
            ui_themes: Vec::new(),
            custom_themes: Vec::new(),
            theme_editor: None,
            menu_index: 0,
            scheme_tab: 0,
            preview: None,
            add_chain: None,
            font_status: None,
            scheme_filter,
            _scheme_filter_events: scheme_filter_events,
            hotkey_filter,
            _hotkey_filter_events: hotkey_filter_events,
            plugins_tab: 1,
            plugin_install: None,
            plugin_status: PluginStatus::default(),
            install_focused: false,
            plugin_filter,
            _plugin_filter_events: plugin_filter_events,
            config_editor,
            _config_editor_events: config_editor_events,
            config_loaded: String::new(),
            config_crlf: false,
            config_check: Ok(()),
            config_stale: true,
            config_defaults: None,
            #[cfg(feature = "stats")]
            stats_editor: None,
            #[cfg(feature = "stats")]
            stats_data: crate::stats_bar::BarData::default(),
            #[cfg(feature = "harness")]
            harness_rows: None,
            #[cfg(feature = "harness")]
            harness_task: None,
        };
        // The first row that is not a heading, as when a page is chosen.
        settings.select_section(0);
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

    /// Whether a page shows: a module's page only while the module is on.
    fn shown(&self, section: Section) -> bool {
        section.shown(|id| {
            self.modules
                .iter()
                .any(|module| module.id == id && module.enabled)
        })
    }

    /// Shows one section, as Tabby opens settings at a given tab.
    pub(crate) fn show_section(&mut self, section: Section, cx: &mut Context<Self>) {
        if !self.shown(section) {
            return;
        }
        if let Some(index) = SECTIONS.iter().position(|candidate| *candidate == section) {
            self.select_section(index);
            cx.notify();
        }
    }

    /// The open editor keeps the focus when the settings tab gets it back.
    pub(crate) fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        // The plugin installer's URL field keeps the keyboard until Escape.
        if let Some(focus) = self.install_focus(cx) {
            return focus;
        }
        if let Some((editor, _)) = &self.theme_editor
            && self.message.is_none()
        {
            return editor.read(cx).focus_handle(cx);
        }
        self.editor.as_ref().map_or_else(
            || self.focus.clone(),
            |(editor, _)| editor.read(cx).focus_handle(),
        )
    }

    /// The custom UI themes: the Theme dropdown lists them after the built-in ones, and the
    /// theme editor starts from or edits them.
    pub(crate) fn set_custom_themes(
        &mut self,
        themes: Vec<dt_core::theme::UiTheme>,
        cx: &mut Context<Self>,
    ) {
        self.ui_themes = themes.iter().map(|theme| theme.name.clone()).collect();
        self.custom_themes = themes;
        self.sync_theme_editor(cx);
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
        for view in std::iter::once(&self.config_editor).chain(&self.config_defaults) {
            view.update(cx, |view, _| view.set_theme(theme));
        }
        self.modules = modules;
        self.status = status;
        // A module turned off takes its page away: Plugins, where it was turned off, shows.
        if !self.shown(self.current())
            && let Some(index) = SECTIONS.iter().position(|page| *page == Section::Plugins)
        {
            self.select_section(index);
        }
        self.config_stale = true;
        #[cfg(feature = "stats")]
        self.sync_stats_editor(cx);
        self.sync_theme_editor(cx);
        self.dump(cx);
        cx.notify();
    }

    fn select_section(&mut self, index: usize) {
        self.section = index;
        // The harness page reads the versions again each time it opens.
        #[cfg(feature = "harness")]
        {
            self.harness_rows = None;
            self.harness_task = None;
        }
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
        self.plugins_tab = 1;
        self.config_stale = true;
    }

    /// The typed fields of the current page, including the Advanced tab of profiles and the
    /// Application page's Updates block while the updater is on, and the Window page's dark and
    /// light themes while the theme follows the system.
    fn current_fields(&self) -> &'static [Field] {
        let on = |id: &str| {
            self.modules
                .iter()
                .find(|module| module.id == id)
                .is_none_or(|module| module.enabled)
        };
        crate::settings_model::visible_fields(self.page_fields(), on)
    }

    /// The page's rows before the module filter of [`Self::current_fields`].
    fn page_fields(&self) -> &'static [Field] {
        if self.current() == Section::Window {
            return crate::settings_model::window_fields(&self.config);
        }
        #[cfg(feature = "updater")]
        if self.current() == Section::Application
            && self
                .modules
                .iter()
                .any(|module| module.id == dt_mod_updater::ID && module.enabled)
        {
            return crate::settings_model::application_with_updates();
        }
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
    fn rows(&self, cx: &gpui::App) -> Vec<(String, String)> {
        match self.current() {
            Section::Hotkeys => self
                .shown_actions(cx)
                .into_iter()
                .map(|entry| (entry.title.to_owned(), binding_text(&self.config, entry)))
                .collect(),
            Section::Plugins => self
                .shown_modules(cx)
                .into_iter()
                .filter_map(|index| self.modules.get(index))
                .map(|module| (module.name.clone(), module.state.clone()))
                .collect(),
            Section::ConfigFile => vec![("File".to_owned(), self.path.clone())],
            Section::QuickCommands | Section::Highlight => self.module_rows(self.current()),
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
            Section::ConfigFile => window.focus(&self.config_editor.read(cx).focus_handle()),
            Section::QuickCommands | Section::Highlight => self.module_row_activated(window, cx),
            Section::Plugins => {
                let shown = self.shown_modules(cx);
                if let Some(module) = shown
                    .get(self.row)
                    .and_then(|index| self.modules.get(*index))
                    .filter(|module| module.plugin.as_ref().is_none_or(|p| p.loadable))
                {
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
                if let Some(entry) = self.shown_actions(cx).get(self.row) {
                    self.recording = Some((entry.id, None));
                }
            }
            _ => {
                if let Some(index) = self.row.checked_sub(self.fields_offset()) {
                    self.activate_field(index, step, window, cx);
                }
            }
        }
    }

    /// Keys while a dropdown is open: Up and Down move, Enter picks, Escape closes.
    fn on_menu_key(&mut self, key: &str, cx: &mut Context<Self>) {
        let count = self
            .open_choice
            .and_then(|index| self.current_fields().get(index))
            .map_or(0, |field| self.choice_labels(&field.kind).0.len());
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
            || self.theme_editor.is_some()
        {
            return;
        }
        cx.stop_propagation();
        if let Some(recording) = self.recording {
            self.record(recording, event, cx);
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
            self.rows(cx).len()
        };
        let shift = event.keystroke.modifiers.shift;
        let held = event.keystroke.modifiers;
        if self.current() == Section::ConfigFile && key == "s" && (held.control || held.platform) {
            self.save_config_text(cx);
            return;
        }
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
                let mut next = self.section;
                for _ in 0..len {
                    next = if shift {
                        (next + len - 1) % len
                    } else {
                        (next + 1) % len
                    };
                    if self.shown(SECTIONS[next]) {
                        break;
                    }
                }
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
            "delete" | "backspace" if self.current() == Section::Hotkeys => {
                if let Some(entry) = self.shown_actions(cx).get(self.row) {
                    let count = crate::settings_model::bindings(&self.config, entry).len();
                    if let Some(last) = count.checked_sub(1) {
                        self.remove_hotkey(entry.id, last, cx);
                    }
                }
            }
            "enter" | "right" | "space" => self.change(1, window, cx),
            "left" => self.change(-1, window, cx),
            _ => {}
        }
        self.dump(cx);
        cx.notify();
    }

    #[cfg(feature = "vault")]
    fn render_vault_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        self.render_vault(cx)
    }

    #[cfg(not(feature = "vault"))]
    fn render_vault_page(&self, cx: &mut Context<Self>) -> gpui::Div {
        let rows = self.rows(cx);
        self.render_list(rows, cx)
    }

    /// Writes the sidebar, the page and the row to `DUSKTERM_TEST_DUMP` for real-key flows.
    fn dump(&self, cx: &gpui::App) {
        let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_DUMP") else {
            return;
        };
        let mut lines = Vec::new();
        let mut separated = false;
        for section in SECTIONS.into_iter().filter(|section| self.shown(*section)) {
            if section != Section::Application && !section.prioritized() && !separated {
                lines.push("|".to_owned());
                separated = true;
            }
            lines.push(section.title().to_owned());
        }
        lines.push(format!("selected={}", self.current().title()));
        lines.push(format!("page_title={}", tr(self.current().page_title())));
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
                .rows(cx)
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
        if let Some(field) = self
            .open_choice
            .and_then(|index| self.current_fields().get(index))
        {
            let (labels, _) = self.choice_labels(&field.kind);
            lines.push(format!("choices={}", labels.join("|")));
        }
        if let Some(status) = &self.status {
            lines.push(format!("status={}", status.replace('\n', " | ")));
        }
        if self.current() == Section::ConfigFile {
            let valid = self.config_check.is_ok();
            lines.push(format!(
                "config_check={}",
                if valid { "ok" } else { "invalid" }
            ));
            lines.push(format!(
                "config_button={}",
                if valid {
                    "Save and apply"
                } else {
                    "Invalid syntax"
                }
            ));
            lines.push(format!("opacity={}", self.config.appearance.opacity));
            let editor = self.config_editor.read(cx);
            let (first, last) = editor.visible();
            lines.push(format!(
                "config_view={first},{last},{}",
                editor.cursor_line()
            ));
        }
        if let Some((editor, _)) = &self.editor {
            lines.push(format!("editor_focus={}", editor.read(cx).focused_label()));
        }
        if let Some((editor, _)) = &self.theme_editor {
            lines.extend(editor.read(cx).dump_lines());
        }
        if self.message.is_some() {
            lines.push("message=open".to_owned());
        }
        lines.push(format!("ui_theme={}", self.config.appearance.theme));
        let _ = std::fs::write(path, lines.join("\n"));
    }

    /// Tabby's sidebar: the same at every window width, scrolling on its own when the window is
    /// too short for it; a label too long for one line wraps, as a Bootstrap nav link does.
    fn render_sidebar(&self, cx: &mut Context<Self>) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        // Tabby's `.nav`: 222 px wide, 20 px by 10 px of padding, `overflow-y: auto`, a gap after
        // the prioritized pages.
        let mut nav = div()
            .id("settings-sidebar")
            .flex()
            .flex_col()
            .flex_none()
            .w(px(SIDEBAR_WIDTH))
            .px(px(10.0))
            .py(px(20.0))
            .gap(px(2.0))
            .overflow_y_scroll()
            // The UI theme's surface, as the brief maps it: sidebar and cards.
            .bg(crate::chrome::surface(theme.panel, &theme))
            .children(crate::layout_probe::probe("settings-sidebar", 10.0));
        let mut separated = false;
        for (index, section) in SECTIONS.iter().enumerate() {
            if !self.shown(*section) {
                continue;
            }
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
                        theme.selected_fg
                    } else {
                        theme.foreground
                    }))
                    .when(active, |item| item.bg(rgb(theme.selected_bg)))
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
                                theme.selected_fg
                            } else {
                                theme.foreground
                            })),
                    )
                    .child(div().flex_1().min_w_0().child(tr(section.title())))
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
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let current = self.current();
        if current == Section::ConfigFile && self.config_stale {
            self.load_config_text(cx);
        }
        #[cfg(feature = "harness")]
        if current == Section::Harnesses && self.harness_task.is_none() {
            self.survey_harnesses(cx);
        }
        #[cfg(feature = "stats")]
        let stats_editor = (current == Section::Stats).then(|| self.stats_editor(window, cx));
        #[cfg(not(feature = "stats"))]
        let stats_editor: Option<gpui::Div> = {
            let _ = window;
            None
        };
        let previewed = matches!(current, Section::Appearance | Section::ColorScheme);
        if previewed && self.preview.is_none() {
            self.preview = Some(preview::Preview::new());
        }
        let preview = self
            .preview
            .as_ref()
            .filter(|_| previewed)
            .map(|preview| preview.element(&self.config, theme));
        let content = if current == Section::Profiles {
            self.render_profiles(cx)
        } else if current == Section::ColorScheme {
            self.render_color_scheme(cx)
        } else if current == Section::Hotkeys {
            self.render_hotkeys(cx)
        } else if current == Section::Plugins {
            self.render_plugins(cx)
        } else if cfg!(feature = "vault") && current == Section::Vault {
            self.render_vault_page(cx)
        } else if current == Section::ConfigFile {
            self.render_config_file(cx)
        } else if self.has_fields() {
            self.render_fields(self.current_fields(), cx)
        } else {
            let rows = self.rows(cx);
            self.render_list(rows, cx)
        };
        // Tabby's `.tab-content`: 20 px top padding, 30 px on the sides, scrolling. The page sits
        // in one block that never shrinks: rows of a scrolling flex column would otherwise be
        // squeezed and the last ones cut off.
        let page = div()
            .flex_none()
            .flex()
            .flex_col()
            .py(px(20.0))
            .px(px(30.0))
            .child(crate::settings_ui::section_header(tr(current.page_title()), theme).mt_0())
            .children(current.note().map(tr).map(|note| {
                div()
                    .mb_2()
                    .text_color(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.5))
                    .child(note)
            }))
            .children(
                self.status
                    .clone()
                    .map(|status| div().mb_2().text_color(rgb(theme.error)).child(status)),
            )
            .children(preview.map(|preview| crate::settings_ui::content_box(preview, theme)))
            .children(stats_editor.map(|editor| crate::settings_ui::content_box(editor, theme)))
            .child(crate::settings_ui::content_box(content, theme));
        let body = div()
            .id("settings-body")
            .flex()
            .flex_col()
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .text_color(rgb(theme.foreground))
            .child(page);
        div()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .relative()
            .size_full()
            .flex()
            .overflow_hidden()
            .bg(crate::chrome::surface(theme.background, &theme))
            .font(font(FONT_FAMILY))
            .text_size(px(14.0))
            .child(self.render_sidebar(cx))
            .child(body)
            .children(self.editor.as_ref().map(|(editor, _)| editor.clone()))
            .children(self.theme_editor.as_ref().map(|(editor, _)| editor.clone()))
            .children(self.profile_overlays())
    }
}
