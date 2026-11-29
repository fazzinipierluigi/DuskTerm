//! The window content: tabs, each holding a tree of panes.

#[cfg(feature = "bench-telemetry")]
mod bench_driver;
#[cfg(test)]
mod theme_sheet;
mod windows;

pub(crate) use windows::WindowSeed;

use crate::connection_bar::{BarButton, ConnKind, EndAction};
use crate::file_watch::{Change, change_of};
use crate::keys::to_chord;
use crate::palette::{Palette, PaletteEvent, PaletteItem, PaletteKind};
use crate::pane::{PaneEvent, PaneOptions, PaneSettings, TerminalPane};
use crate::settings::{ModuleRow, Settings, SettingsEvent};
use dt_config::{Config, ConfigStore, LoadStatus, SchemeMode, TabsLocation, config_dir};
use dt_core::commands::actions;
use dt_core::hotkeys::{HotkeyMap, HotkeyMatcher, HotkeyResult};
use dt_core::i18n::tr;
use dt_core::profiles::{Profile, all_profiles, detect_shells, system_probe};
use dt_core::theme::{Theme, UiTheme};
use dt_core::ui_themes::themes_dir;
use dt_module_api::{CommandOutcome, Registry};
use dt_pty::CommandSpec;
use dt_ui::session::{PaneState, SessionSnapshot, TabState};
use dt_ui::split::{Direction, PaneId, SplitTree};
use dt_ui::tabs::{ClosedTabs, TabId, TabSet};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
#[cfg(feature = "sftp")]
use gpui::StatefulInteractiveElement;
use gpui::{
    AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement, KeyDownEvent,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, Pixels, Point,
    Render, Styled, Subscription, Task, Window, canvas, div, px, relative, rgb,
};
use notify::{RecursiveMode, Watcher};
use std::cell::{Cell, RefCell};
use std::fs::File;
use std::path::{Path, PathBuf};
use std::rc::Rc;
use std::time::Duration;

const CLOSED_TABS: usize = 10;
const MIN_FONT_SIZE: f32 = 6.0;
const MAX_FONT_SIZE: f32 = 48.0;
const DIVIDER_WIDTH: f32 = 6.0;
const RELOAD_DEBOUNCE: Duration = Duration::from_millis(120);
const SESSION_DEBOUNCE: Duration = Duration::from_millis(400);
pub(crate) const SESSION_FILE: &str = "session.toml";
const MODULE_PREFIX: &str = "module:";
/// Actions without a handler yet, hidden from the palette.
const NOT_IN_PALETTE: [&str; 18] = [
    "rearrange-panes",
    "restart-tab",
    "explode-tab",
    "combine-tabs",
    "pin-tab",
    "switch-profile",
    "next-mru-tab",
    "previous-mru-tab",
    "ctrl-c",
    "select-all",
    "clear",
    "search",
    "pane-focus-all",
    "focus-all-tabs",
    "home",
    "end",
    "insert-new-line",
    "command-selector",
];

/// A pane in a tree, with the subscription that reports its events.
pub(crate) struct PaneSlot {
    pub(crate) pane: Entity<TerminalPane>,
    _events: Subscription,
}

/// One tab.
pub(crate) struct Tab {
    pub(crate) tree: SplitTree<PaneSlot>,
    pub(crate) custom_title: Option<String>,
    pub(crate) color: Option<String>,
    /// The tmux window this tab shows in control mode.
    #[cfg(feature = "tmux")]
    pub(crate) tmux: Option<crate::tmux_control::TmuxTab>,
}

impl dt_ui::pane_move::PaneTab<PaneSlot> for Tab {
    fn tree(&self) -> &SplitTree<PaneSlot> {
        &self.tree
    }

    fn tree_mut(&mut self) -> &mut SplitTree<PaneSlot> {
        &mut self.tree
    }
}

impl Tab {
    /// A tab of one tree, with no title or color of its own.
    pub(crate) const fn of(tree: SplitTree<PaneSlot>) -> Self {
        Self {
            tree,
            custom_title: None,
            color: None,
            #[cfg(feature = "tmux")]
            tmux: None,
        }
    }

    /// Whether the session file keeps this tab: a tmux window is tmux's to keep.
    #[cfg(feature = "tmux")]
    const fn is_saved(&self) -> bool {
        self.tmux.is_none()
    }

    #[cfg(not(feature = "tmux"))]
    #[allow(clippy::unused_self)]
    const fn is_saved(&self) -> bool {
        true
    }
}

#[derive(Clone, Copy)]
struct DividerDrag {
    pane: PaneId,
    direction: Direction,
    last: Point<Pixels>,
}

/// Owns the tabs of a window.
#[allow(clippy::struct_excessive_bools, reason = "independent window state")]
pub struct Workspace {
    pub(crate) tabs: TabSet<Tab>,
    closed: ClosedTabs<TabState>,
    hotkeys: HotkeyMatcher,
    pub(crate) config: Config,
    pub(crate) store: Option<ConfigStore>,
    status: Option<String>,
    pub(crate) settings: Option<(Entity<Settings>, Subscription)>,
    /// Settings open as a tab, as Tabby. This is whether that tab is the selected one.
    pub(crate) settings_selected: bool,
    /// Kept alive to receive configuration and theme file events.
    watcher: Option<notify::RecommendedWatcher>,
    pub(crate) theme: Theme,
    /// Custom UI themes from `<config dir>/themes`.
    ui_themes: Vec<UiTheme>,
    /// One line per theme file that was not loaded, shown on the settings page.
    theme_notice: Option<String>,
    /// The theme editor's draft, shown in place of the configured theme while it is open.
    theme_preview: Option<Box<dt_core::ui_themes::ThemeDraft>>,
    /// The desktop's appearance, for `SchemeMode::Auto`.
    system_dark: bool,
    /// Kept alive to follow the desktop's light or dark appearance.
    appearance_watch: Option<Subscription>,
    /// The window's bounds and state as they change, saved with the session on close.
    window_tracker: dt_ui::window_state::WindowTracker,
    /// Whether the platform honors a saved position (not Wayland).
    keep_position: bool,
    /// Kept alive to follow the window's bounds, and to save them when the window goes away.
    window_watch: Vec<Subscription>,
    font_size: f32,
    pub(crate) content: Rc<Cell<Bounds<Pixels>>>,
    divider: Option<DividerDrag>,
    /// A pane held by its header bar, while the button is down.
    pub(crate) pane_drag: Option<crate::pane_bar::PaneDrag>,
    /// Where the tab bar and its tabs are, measured only while a pane is dragged.
    pub(crate) drop_bar: Rc<RefCell<crate::pane_bar::BarGeometry>>,
    /// Another window of the app, opened by a pane dragged out of a window: it neither restores
    /// nor owns the session (the first window saves it, this window's tabs included), and it
    /// leaves the docking hotkey, the updater and the automatic sync to the first window.
    pub(crate) secondary: bool,
    /// This window, to tell it from the app's other windows.
    window_handle: gpui::AnyWindowHandle,
    pub(crate) overlay: Option<(Entity<Palette>, Subscription)>,
    /// Questions another overlay covered, shown again once it closes.
    covered_overlays: Vec<(Entity<Palette>, Subscription)>,
    /// Tabby's tab context menu, when open.
    pub(crate) tab_menu: Option<crate::tab_menu::TabMenu>,
    /// Tabby's `pinTerminalToolbar`, shared by the window's connection panes.
    pin_toolbar: Rc<Cell<bool>>,
    /// The window frame last requested from the platform.
    /// Whether server decorations (Tabby's native frame) were last requested.
    frame_applied: Option<bool>,
    background_applied: Option<gpui::WindowBackgroundAppearance>,
    /// The SSH target whose password the editor's Set password asks for.
    pub(crate) password_to_save: Option<crate::profile_editor::PasswordTarget>,
    /// The SSH profile waiting for its username ("Ask every time").
    #[cfg(feature = "ssh")]
    pub(crate) user_for: Option<Profile>,
    /// The SSH profile whose host the open tmux overlay acts on; `None` is this machine.
    #[cfg(feature = "tmux")]
    pub(crate) tmux_host: Option<String>,
    /// The open tmux list attaches in control mode.
    #[cfg(feature = "tmux")]
    pub(crate) tmux_control_pick: bool,
    /// The SSH profile whose host the open containers list shows; `None` is this machine only.
    #[cfg(feature = "docker")]
    pub(crate) container_host: Option<String>,
    /// The AI harnesses last surveyed, for the actions on one.
    #[cfg(feature = "harness")]
    pub(crate) harnesses: Vec<crate::harness::Found>,
    /// AI harness sessions, usage and notices from hook events; empty until one arrives.
    #[cfg(feature = "harness")]
    pub(crate) harness_log: crate::harness_panel::HarnessLog,
    /// tmux control clients, each with its windows as tabs.
    #[cfg(feature = "tmux")]
    pub(crate) tmux_clients: Vec<crate::tmux_control::TmuxClient>,
    #[cfg(feature = "tmux")]
    pub(crate) tmux_next: u64,
    /// Tabby's selector modal, for profiles.
    pub(crate) selector: Option<(Entity<crate::selector::Selector>, Subscription)>,
    /// `None` when a one-off command runs, so it never replaces the saved session.
    session_path: Option<PathBuf>,
    /// Held for the process lifetime, or until a restart hands it over. Only its owner restores
    /// and saves the session.
    #[cfg_attr(
        not(feature = "updater"),
        allow(dead_code, reason = "held only for its lock")
    )]
    session_lock: Option<File>,
    save_task: Option<Task<()>>,
    welcome: bool,
    /// The first-run card offers the Tabby import: a Tabby configuration was found.
    pub(crate) welcome_tabby: bool,
    modules: Option<Registry>,
    module_picks: Vec<String>,
    /// A Tabby import waiting for the user's confirmation.
    #[cfg(feature = "tabby-import")]
    pub(crate) tabby_plan: Option<Box<dt_mod_tabby_import::ImportPlan>>,
    /// Passwords an applied Tabby import can still move: its vault and keychain entries.
    #[cfg(feature = "tabby-import")]
    pub(crate) tabby_passwords: Option<crate::extras::TabbyPasswords>,
    /// The tab whose color the palette is choosing.
    pub(crate) color_tab: Option<TabId>,
    /// The custom tab color picker, while open, for `color_tab`.
    pub(crate) color_picker: Option<(Entity<crate::color_picker::ColorPicker>, Subscription)>,
    /// Compiled highlight rules shared by every pane, while the module is on.
    highlighter: Option<dt_render::Highlighter>,
    /// The AI chat panel, while open.
    #[cfg(feature = "ai")]
    pub(crate) ai: Option<crate::ai::AiSession>,
    /// What to do once the AI agent starts, such as sending "Explain the last error".
    #[cfg(feature = "ai")]
    pub(crate) ai_after_start: Option<crate::ai::AfterStart>,
    /// Config sync: a run in progress, a pull being saved, a quiet automatic run.
    #[cfg(feature = "sync")]
    pub(crate) sync: SyncState,
    #[cfg(feature = "ssh")]
    pub(crate) pending_ssh: Option<Profile>,
    #[cfg(feature = "ssh")]
    pub(crate) ssh_probes: crate::ssh::ProbeTracker,
    #[cfg(feature = "ssh")]
    pub(crate) ssh_queue: crate::ssh::SshQueue,
    #[cfg(feature = "ssh")]
    pub(crate) ssh_prompt: crate::ssh_prompt::PromptState,
    #[cfg(feature = "mcp-server")]
    pub(crate) mcp: crate::ai::mcp::McpState,
    /// Tabby's message box on screen: a sync conflict, a restore or an update question.
    pub(crate) dialog: Option<(Entity<crate::message_box::MessageBox>, gpui::Subscription)>,
    /// The dialogs waiting behind the one on screen.
    pub(crate) dialogs: crate::message_box::DialogQueue<(
        crate::message_box::DialogSpec,
        crate::message_box::DialogDone,
    )>,
    #[cfg(feature = "updater")]
    pub(crate) updater: crate::updater_ui::UpdaterState,
    /// The system stats bar, while its module is on.
    #[cfg(feature = "stats")]
    pub(crate) stats: Option<crate::stats_bar::StatsBar>,
    #[cfg(feature = "wasm")]
    pub(crate) plugins: crate::plugins::PluginState,
    /// Tabby's docking and global toggle-window hotkey.
    pub(crate) quake: crate::quake::QuakeState,
    #[cfg(feature = "vault")]
    pub(crate) vault: crate::vault::VaultSession,
    #[cfg(feature = "sftp")]
    pub(crate) sftp: Option<crate::sftp::OpenPanel>,
    #[cfg(feature = "sftp")]
    pub(crate) sftp_prompt: Option<crate::sftp::SftpPrompt>,
    #[cfg(feature = "sftp")]
    pub(crate) transfers: Vec<crate::sftp::TransferItem>,
    /// Remote files open in an editor, uploaded on each save.
    #[cfg(feature = "sftp")]
    pub(crate) edits: Vec<crate::sftp::EditCopy>,
    /// The session waiting for a typed `sudo` password.
    #[cfg(feature = "sftp")]
    pub(crate) sudo_session: Option<std::sync::Arc<dt_mod_ssh::SshSession>>,
}

/// What a window does once its last terminal tab is gone, as Tabby's `lastTabClosesWindow`:
/// the window closes only with its last tab of any kind, so an open Settings tab keeps it.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum NoTerminalTab {
    /// Settings is still open as a tab: it becomes the selected one.
    ShowSettings,
    CloseWindow,
    /// "Last tab closes window" is off: a new default tab takes the place of the last one.
    OpenTab,
}

const fn when_no_terminal_tab(settings_open: bool, last_tab_closes_window: bool) -> NoTerminalTab {
    if settings_open {
        NoTerminalTab::ShowSettings
    } else if last_tab_closes_window {
        NoTerminalTab::CloseWindow
    } else {
        NoTerminalTab::OpenTab
    }
}

fn acquire_session_lock(dir: &Path) -> Option<File> {
    let file = File::options()
        .create(true)
        .write(true)
        .truncate(false)
        .open(dir.join("session.lock"))
        .ok()?;
    file.try_lock().ok()?;
    Some(file)
}

fn protected_message(reason: &str) -> String {
    dt_core::i18n::tr_with(
        "Settings are not being saved because {reason}",
        &[("reason", reason)],
    )
}

/// The scheme the configuration selects for the desktop's appearance, as Tabby's
/// `colorSchemeMode`, with the generated 256-color palette when enabled. "Follow the system
/// theme" picks the dark or light UI theme from `system_dark`, and "Follow the UI theme" gives
/// the terminal that theme's own scheme.
fn theme_for(config: &Config, system_dark: bool, custom: &[UiTheme]) -> Theme {
    let light = match config.appearance.color_scheme_mode {
        SchemeMode::Auto => !system_dark,
        SchemeMode::Dark => false,
        SchemeMode::Light => true,
    };
    // A scheme that is gone falls back to Dusk, still under the chosen UI theme.
    let scheme = dt_core::theme::slot_scheme(config, custom, light, system_dark);
    // Tabby's `appearance.theme`: fixed chrome, or chrome derived from the scheme.
    let ui = dt_core::theme::effective_ui_theme(&config.appearance, system_dark);
    let mut theme = dt_core::theme::ui_theme(ui, custom, &scheme, !light);
    theme.bold_is_bright = config.terminal.bold_is_bright;
    // Tabby's window opacity: 0.1 to 1.0, as an alpha on the window's backgrounds.
    #[allow(
        clippy::cast_possible_truncation,
        clippy::cast_sign_loss,
        reason = "opacity is clamped to 0.1..=1.0"
    )]
    {
        theme.alpha = (config.appearance.opacity.clamp(0.1, 1.0) * 255.0).round() as u8;
    }
    if config.terminal.palette_generate {
        theme.with_generated_palette(config.terminal.palette_harmonious)
    } else {
        theme
    }
}

/// Config sync state of the workspace.
#[cfg(feature = "sync")]
#[derive(Default)]
pub(crate) struct SyncState {
    pub(crate) running: bool,
    /// A pull is being saved: it must not schedule another automatic sync.
    pub(crate) from_remote: bool,
    /// An automatic run reports only failures.
    pub(crate) quiet: bool,
    /// The pending automatic run.
    pub(crate) auto: Option<gpui::Task<()>>,
    /// Seconds before the next periodic run after a failure; 0 after a success.
    pub(crate) backoff: u64,
}

/// Applies the terminal font and returns the theme for the desktop's current appearance.
fn startup_look(
    config: &Config,
    custom: &[UiTheme],
    window: &Window,
    cx: &gpui::App,
) -> (Theme, bool) {
    crate::fonts::apply(config, cx);
    apply_language(config);
    let system_dark = is_dark(window.appearance());
    (theme_for(config, system_dark, custom), system_dark)
}

/// The custom UI themes and the notice for the files that were not loaded, one line each.
fn load_ui_themes() -> (Vec<UiTheme>, Option<String>) {
    let (themes, errors) = dt_core::ui_themes::load_ui_themes(&themes_dir());
    let lines: Vec<String> = errors
        .iter()
        .map(|error| {
            tracing::warn!(file = %error.file.display(), message = %error.message, "theme file not loaded");
            let file = error
                .file
                .file_name()
                .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
            dt_core::i18n::tr_with(
                "Theme file {file} was not loaded: {message}",
                &[("file", &file), ("message", &error.message)],
            )
        })
        .collect();
    (themes, (!lines.is_empty()).then(|| lines.join("\n")))
}

/// Tabby's `language`, or the system's when unset.
fn apply_language(config: &Config) {
    dt_core::i18n::set_language(dt_core::i18n::Language::resolve(
        config.general.language.as_deref(),
    ));
}

fn is_dark(appearance: gpui::WindowAppearance) -> bool {
    matches!(
        appearance,
        gpui::WindowAppearance::Dark | gpui::WindowAppearance::VibrantDark
    )
}

fn pane_state(slot: &PaneSlot, cx: &gpui::App) -> PaneState {
    let pane = slot.pane.read(cx);
    PaneState {
        profile: pane.profile_id().map(str::to_owned),
        cwd: pane.cwd().map(str::to_owned),
    }
}

fn tab_state(tab: &Tab, cx: &gpui::App) -> Option<TabState> {
    let layout = tab.tree.to_layout(|slot| pane_state(slot, cx))?;
    Some(TabState {
        title: tab.custom_title.clone(),
        color: tab.color.clone(),
        focused: tab.tree.focused_index(),
        layout,
        tmux: None,
    })
}

/// A pane that waits for a profile's secret environment.
fn waiting_options(options: &PaneOptions) -> PaneOptions {
    PaneOptions {
        waiting: Some(tr("Reading secrets...").to_owned()),
        profile_id: options.profile_id.clone(),
        cwd: options.cwd.clone(),
        ..PaneOptions::default()
    }
}

fn profile_options(profile: Profile, cwd: Option<PathBuf>) -> PaneOptions {
    let cwd = profile.cwd.as_ref().map(PathBuf::from).or(cwd);
    PaneOptions {
        command: Some(CommandSpec::new(profile.command, profile.args)),
        cwd,
        env: crate::secret_env::expand_plain(profile.env),
        profile_id: Some(profile.id),
        integrate: profile.builtin,
        ..PaneOptions::default()
    }
}

impl Workspace {
    /// Opens the first tab. `command` replaces the shell in that tab only.
    pub fn new(command: Option<CommandSpec>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self::build(command, None, window, cx)
    }

    /// Another window of the app, with the tabs `seed` gives it.
    pub(crate) fn new_window(
        seed: WindowSeed,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::build(None, Some(seed), window, cx)
    }

    #[allow(clippy::too_many_lines, reason = "one initializer per workspace part")]
    fn build(
        command: Option<CommandSpec>,
        seed: Option<WindowSeed>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        // The platform window and its renderer (swap chain, shaders) exist now.
        crate::probe::mark("window_created");
        let command_mode = command.is_some();
        let secondary = seed.is_some();
        let dir = config_dir();
        let (store, first_run) = match ConfigStore::open(&dir) {
            Ok((store, report)) => (Some(store), report.config == LoadStatus::Missing),
            Err(error) => {
                tracing::warn!(%error, "running with default settings");
                (None, false)
            }
        };
        let session_lock = if command_mode || secondary || store.is_none() {
            None
        } else {
            acquire_session_lock(&dir)
        };
        let session_path = session_lock.is_some().then(|| dir.join(SESSION_FILE));
        let config = store
            .as_ref()
            .map_or_else(Config::default, |store| store.config().clone());
        let status = store
            .as_ref()
            .and_then(|store| store.protected_reason().map(protected_message));
        // Read at startup only when a configuration directory is in use, as the config file.
        let (ui_themes, theme_notice) = if store.is_some() {
            load_ui_themes()
        } else {
            (Vec::new(), None)
        };
        let (theme, system_dark) = startup_look(&config, &ui_themes, window, cx);
        crate::probe::mark("config_loaded");
        let hotkeys = HotkeyMatcher::new(HotkeyMap::from_config(&config.hotkeys));
        let font_size = config.terminal.font_size;
        let welcome = first_run && !command_mode && !secondary && config.general.enable_welcome_tab;
        let modules = match Registry::new(crate::modules::builtin()) {
            Ok(mut registry) => {
                crate::modules::apply_config(&mut registry, &config);
                if let Err(error) = registry.startup() {
                    tracing::warn!(%error, "a module failed at startup");
                }
                Some(registry)
            }
            Err(error) => {
                tracing::error!(%error, "running without modules");
                None
            }
        };
        crate::probe::mark("modules_started");
        let mut workspace = Self {
            tabs: TabSet::new(),
            closed: ClosedTabs::with_capacity(CLOSED_TABS),
            hotkeys,
            config,
            store,
            status,
            settings: None,
            settings_selected: false,
            watcher: None,
            theme,
            ui_themes,
            theme_notice,
            theme_preview: None,
            system_dark,
            appearance_watch: None,
            window_tracker: dt_ui::window_state::WindowTracker::default(),
            keep_position: crate::window_memory::keeps_position(cx),
            window_watch: Vec::new(),
            font_size,
            content: Rc::new(Cell::new(Bounds::default())),
            divider: None,
            pane_drag: None,
            drop_bar: Rc::default(),
            secondary,
            window_handle: window.window_handle(),
            overlay: None,
            covered_overlays: Vec::new(),
            selector: None,
            password_to_save: None,
            tab_menu: None,
            pin_toolbar: Rc::new(Cell::new(true)),
            frame_applied: None,
            background_applied: None,
            #[cfg(feature = "ssh")]
            user_for: None,
            #[cfg(feature = "tmux")]
            tmux_host: None,
            #[cfg(feature = "tmux")]
            tmux_control_pick: false,
            #[cfg(feature = "docker")]
            container_host: None,
            #[cfg(feature = "harness")]
            harnesses: Vec::new(),
            #[cfg(feature = "harness")]
            harness_log: crate::harness_panel::HarnessLog::default(),
            #[cfg(feature = "tmux")]
            tmux_clients: Vec::new(),
            #[cfg(feature = "tmux")]
            tmux_next: 1,
            session_path,
            session_lock,
            save_task: None,
            welcome,
            welcome_tabby: welcome && crate::welcome::tabby_config_found(),
            modules,
            module_picks: Vec::new(),
            highlighter: None,
            color_tab: None,
            color_picker: None,
            #[cfg(feature = "tabby-import")]
            tabby_plan: None,
            #[cfg(feature = "tabby-import")]
            tabby_passwords: None,
            #[cfg(feature = "ai")]
            ai: None,
            #[cfg(feature = "ai")]
            ai_after_start: None,
            #[cfg(feature = "sync")]
            sync: SyncState::default(),
            #[cfg(feature = "ssh")]
            pending_ssh: None,
            #[cfg(feature = "ssh")]
            ssh_probes: crate::ssh::ProbeTracker::default(),
            #[cfg(feature = "ssh")]
            ssh_queue: crate::ssh::SshQueue::default(),
            #[cfg(feature = "ssh")]
            ssh_prompt: crate::ssh_prompt::PromptState::default(),
            #[cfg(feature = "mcp-server")]
            mcp: crate::ai::mcp::McpState::default(),
            dialog: None,
            dialogs: crate::message_box::DialogQueue::default(),
            #[cfg(feature = "updater")]
            updater: crate::updater_ui::UpdaterState::default(),
            #[cfg(feature = "stats")]
            stats: None,
            #[cfg(feature = "wasm")]
            plugins: crate::plugins::PluginState::default(),
            quake: crate::quake::QuakeState::default(),
            #[cfg(feature = "vault")]
            vault: crate::vault::VaultSession::default(),
            #[cfg(feature = "sftp")]
            sftp: None,
            #[cfg(feature = "sftp")]
            sftp_prompt: None,
            #[cfg(feature = "sftp")]
            transfers: Vec::new(),
            #[cfg(feature = "sftp")]
            sudo_session: None,
            #[cfg(feature = "sftp")]
            edits: Vec::new(),
        };
        workspace.highlighter = workspace.build_highlighter();
        #[cfg(feature = "wasm")]
        workspace.sync_plugins();
        let options = PaneOptions {
            command,
            ..PaneOptions::default()
        };
        workspace.watch_config(window, cx);
        workspace.watch_appearance(window, cx);
        workspace.watch_window(window, cx);
        crate::probe::mark("watchers_started");
        if let Some(seed) = seed {
            workspace.plant(seed, window, cx);
            return workspace;
        }
        #[cfg(feature = "updater")]
        workspace.recover_updater();
        let restored = !command_mode
            && workspace.config.general.recover_tabs
            && workspace.restore_session(window, cx);
        // Tabby's "Auto-open a terminal on app start"; a command always gets its tab.
        if !restored && (command_mode || workspace.config.terminal.auto_open) {
            workspace.open_tab(options, window, cx);
        }
        #[cfg(feature = "bench-telemetry")]
        workspace.start_bench_driver(window, cx);
        #[cfg(feature = "sync")]
        if !command_mode && crate::sync_ui::auto_sync(&workspace.config) {
            workspace.sync.quiet = true;
            workspace.run_sync(std::collections::BTreeMap::new(), window, cx);
        }
        #[cfg(feature = "updater")]
        if !command_mode {
            workspace.start_updater(window, cx);
        }
        workspace.start_ui_font(cx);
        workspace
    }

    /// The interface font from the config; on Linux, the desktop's interface font is read off
    /// the UI thread and applied when it answers.
    fn start_ui_font(&self, cx: &mut Context<Self>) {
        crate::ui_font::apply(&self.config);
        #[cfg(target_os = "linux")]
        if !self.secondary {
            let job = cx
                .background_executor()
                .spawn(async { crate::ui_font::desktop_family() });
            cx.spawn(async move |this, cx| {
                let family = job.await;
                let _ = this.update(cx, |this, cx| {
                    crate::ui_font::set_system(family);
                    crate::ui_font::apply(&this.config);
                    cx.refresh_windows();
                });
            })
            .detach();
        }
        #[cfg(not(target_os = "linux"))]
        let _ = cx;
    }

    /// Follows the window's size and state, and saves them with the session when the window
    /// closes or the app quits. Only the session's owner saves.
    fn watch_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (mode, rect) = crate::window_memory::current(window);
        self.window_tracker.observe(mode, rect);
        self.window_watch = vec![
            cx.observe_window_bounds(window, |this, window, _| {
                let (mode, rect) = crate::window_memory::current(window);
                this.window_tracker.observe(mode, rect);
            }),
            cx.on_release(Self::release_session),
            cx.on_app_quit(|this, cx| {
                // Only the session's owner saves: the other windows are in its file.
                if this.session_path.is_some() {
                    this.save_on_close(cx);
                }
                async {}
            }),
        ];
    }

    /// Writes the session one last time, with the window's state, when the window goes away.
    /// A pending debounced save is replaced by this one.
    fn save_on_close(&mut self, cx: &mut gpui::App) {
        self.save_task = None;
        let Some(path) = self.session_path.take() else {
            // Another window going away: the session's owner saves without it.
            if self.secondary {
                Self::save_soon(cx);
            }
            return;
        };
        if let Err(error) = self.session_snapshot(cx).save(&path) {
            tracing::warn!(%error, "could not save the session");
        }
    }

    /// Re-applies the color scheme when the desktop switches between light and dark.
    fn watch_appearance(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.appearance_watch = Some(cx.observe_window_appearance(window, |this, window, cx| {
            let dark = is_dark(window.appearance());
            if dark != this.system_dark {
                this.system_dark = dark;
                this.apply_config(this.config.clone(), cx);
            }
        }));
    }

    pub(crate) fn spawn_slot(
        &self,
        mut options: PaneOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneSlot {
        options.settings = self.pane_settings();
        let pane = cx.new(|cx| TerminalPane::new(options, window, cx));
        let highlighter = self.highlighter.clone();
        let separators = self.config.terminal.word_separator.clone();
        let background = self.background_image();
        let report = self.plugins_read_output();
        let pin = self.pin_toolbar.clone();
        pane.update(cx, |pane, cx| {
            pane.set_toolbar_pin(pin);
            pane.set_highlighter(highlighter, cx);
            pane.set_word_separators(&separators);
            pane.set_background(background, cx);
            pane.set_report_output(report);
        });
        #[cfg(feature = "save-output")]
        self.auto_log(&pane, cx);
        let events = cx.subscribe_in(&pane, window, Self::on_pane_event);
        PaneSlot {
            pane,
            _events: events,
        }
    }

    pub(crate) fn pane_settings(&self) -> PaneSettings {
        let mut settings =
            PaneSettings::from_config(&self.config.terminal, self.theme, self.font_size);
        settings.links = self.module_enabled("linkifier");
        settings.zmodem = self.module_enabled("zmodem");
        settings.sftp = self.module_enabled("sftp");
        #[cfg(feature = "harness")]
        {
            settings.export_pane_id = self.module_enabled(dt_mod_harness::ID);
        }
        settings
    }

    pub(crate) fn all_panes(&self) -> Vec<Entity<TerminalPane>> {
        self.tabs
            .iter()
            .flat_map(|(_, tab)| {
                tab.tree
                    .ids()
                    .into_iter()
                    .filter_map(|id| tab.tree.get(id).map(|slot| slot.pane.clone()))
            })
            .collect()
    }

    fn apply_panes(&mut self, cx: &mut Context<Self>) {
        let settings = self.pane_settings();
        self.highlighter = self.build_highlighter();
        let background = self.background_image();
        let report = self.plugins_read_output();
        for pane in self.all_panes() {
            let highlighter = self.highlighter.clone();
            let separators = self.config.terminal.word_separator.clone();
            let background = background.clone();
            pane.update(cx, |pane, cx| {
                pane.apply_settings(settings, cx);
                pane.set_highlighter(highlighter, cx);
                pane.set_word_separators(&separators);
                pane.set_background(background, cx);
                pane.set_report_output(report);
            });
        }
    }

    /// Makes `config` the active configuration.
    fn apply_config(&mut self, config: Config, cx: &mut Context<Self>) {
        if config.hotkeys != self.config.hotkeys {
            self.hotkeys
                .set_map(HotkeyMap::from_config(&config.hotkeys));
        }
        if (config.terminal.font_size - self.config.terminal.font_size).abs() > f32::EPSILON {
            self.font_size = config.terminal.font_size;
        }
        self.theme = self.look(&config);
        apply_language(&config);
        crate::ui_font::apply(&config);
        if config.terminal.font_family != self.config.terminal.font_family
            || config.terminal.fallback_font != self.config.terminal.fallback_font
        {
            crate::fonts::apply(&config, cx);
        }
        if let Some(registry) = &mut self.modules {
            crate::modules::apply_config(registry, &config);
        }
        self.config = config;
        #[cfg(feature = "wasm")]
        self.sync_plugins();
        self.apply_panes(cx);
        self.sync_settings(cx);
        cx.notify();
    }

    fn module_rows(&self) -> Vec<ModuleRow> {
        #[allow(unused_mut, reason = "plugin rows are added with the wasm feature")]
        let mut rows = self.builtin_module_rows();
        #[cfg(feature = "wasm")]
        rows.extend(self.plugin_rows());
        rows
    }

    fn builtin_module_rows(&self) -> Vec<ModuleRow> {
        self.modules.as_ref().map_or_else(Vec::new, |registry| {
            registry
                .status()
                .iter()
                .map(|status| ModuleRow {
                    id: status.manifest.id.to_owned(),
                    name: status.manifest.name.to_owned(),
                    description: status.manifest.description.to_owned(),
                    state: crate::modules::state_text(status),
                    enabled: status.enabled,
                    plugin: None,
                })
                .collect()
        })
    }

    /// The background module's image and opacity, while the module is on and the file exists.
    #[cfg_attr(not(feature = "background"), allow(clippy::unused_self))]
    pub(crate) fn background_image(&self) -> Option<(std::path::PathBuf, f32)> {
        #[cfg(feature = "background")]
        {
            if !self.module_enabled(dt_mod_background::ID) {
                return None;
            }
            let table = self.config.module_settings.get(dt_mod_background::ID)?;
            let path = std::path::PathBuf::from(table.get("image")?.as_str()?);
            let opacity =
                dt_mod_background::opacity(table.get("opacity").and_then(toml::Value::as_float));
            path.is_file().then_some((path, opacity))
        }
        #[cfg(not(feature = "background"))]
        None
    }

    /// Whether an enabled plugin reads command output, so panes copy it.
    #[cfg_attr(not(feature = "wasm"), allow(clippy::unused_self))]
    fn plugins_read_output(&self) -> bool {
        #[cfg(feature = "wasm")]
        return self.plugins.reads_output();
        #[cfg(not(feature = "wasm"))]
        false
    }

    /// Whether a compiled module is enabled in the current config.
    pub(crate) fn module_enabled(&self, id: &str) -> bool {
        self.modules
            .as_ref()
            .is_some_and(|registry| registry.is_enabled(id))
    }

    /// Turns a module on, as its switch in Settings does.
    pub(crate) fn enable_module(&mut self, id: &str, cx: &mut Context<Self>) {
        let mut config = self.config.clone();
        config.modules.insert(id.to_owned(), true);
        self.commit_config(config, cx);
    }

    fn toggle_module(&mut self, id: &str, cx: &mut Context<Self>) {
        // A plugin is off until the user turns it on; its choice is kept with the modules'.
        if id.starts_with("plugin:") {
            let mut config = self.config.clone();
            let on = config.modules.get(id).copied().unwrap_or(false);
            config.modules.insert(id.to_owned(), !on);
            self.commit_config(config, cx);
            return;
        }
        let enabled = self.modules.as_ref().is_some_and(|registry| {
            registry
                .status()
                .iter()
                .any(|status| status.manifest.id == id && status.enabled)
        });
        let mut config = self.config.clone();
        config.modules.insert(id.to_owned(), !enabled);
        self.commit_config(config, cx);
    }

    fn run_module_command(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(registry) = &mut self.modules else {
            return;
        };
        let outcome = registry
            .run_command(id)
            .unwrap_or_else(|error| CommandOutcome::Message(error.to_string()));
        if matches!(outcome, CommandOutcome::None) && self.run_extra_command(id, window, cx) {
            return;
        }
        #[cfg(feature = "ai")]
        if id.starts_with("ai.") && matches!(outcome, CommandOutcome::None) {
            self.run_ai_command(id, window, cx);
            return;
        }
        match outcome {
            CommandOutcome::None => {}
            CommandOutcome::SendText(text) => self.send_text(text, cx),
            CommandOutcome::Message(message) => {
                self.module_picks.clear();
                let items = vec![PaletteItem {
                    id: String::new(),
                    title: message,
                    detail: None,
                }];
                self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
            }
            CommandOutcome::Pick(picks) => {
                let items = picks
                    .iter()
                    .enumerate()
                    .map(|(index, pick)| PaletteItem {
                        id: index.to_string(),
                        title: pick.label.clone(),
                        detail: pick.detail.clone(),
                    })
                    .collect();
                self.module_picks = picks.into_iter().map(|pick| pick.text).collect();
                self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
            }
        }
    }

    fn send_text(&self, text: String, cx: &mut Context<Self>) {
        if let Some(pane) = self.active_pane() {
            pane.update(cx, |pane, cx| pane.send_user_input(text.into_bytes(), cx));
        }
    }

    fn sync_settings(&self, cx: &mut Context<Self>) {
        if let Some((settings, _)) = &self.settings {
            let (config, theme, status) = (self.config.clone(), self.theme, self.settings_status());
            let rows = self.module_rows();
            let custom = self.ui_themes.clone();
            settings.update(cx, |settings, cx| {
                settings.set_custom_themes(custom, cx);
                settings.sync(config, theme, rows, status, cx);
            });
        }
        #[cfg(feature = "wasm")]
        self.sync_plugin_status(cx);
    }

    /// Shows the plugin installer's spinner or last notice on the Plugins page.
    #[cfg(feature = "wasm")]
    pub(crate) fn sync_plugin_status(&self, cx: &mut Context<Self>) {
        if let Some((settings, _)) = &self.settings {
            let status = self.plugin_status();
            settings.update(cx, |settings, cx| settings.set_plugin_status(status, cx));
        }
    }

    /// The settings page's notice: the configuration's, then the theme files'.
    fn settings_status(&self) -> Option<String> {
        match (&self.status, &self.theme_notice) {
            (Some(status), Some(themes)) => Some(format!("{status}\n{themes}")),
            (status, themes) => status.clone().or_else(|| themes.clone()),
        }
    }

    /// The look of `config`, or of the theme editor's draft while it is open: the draft takes
    /// the place of the theme it edits and is shown as the theme.
    fn look(&self, config: &Config) -> Theme {
        let Some(draft) = &self.theme_preview else {
            return theme_for(config, self.system_dark, &self.ui_themes);
        };
        let custom = dt_core::ui_themes::with_preview(&self.ui_themes, draft);
        let mut previewed = config.clone();
        previewed.appearance.theme.clone_from(&draft.theme.name);
        theme_for(&previewed, self.system_dark, &custom)
    }

    /// Shows the theme editor's draft in the whole window, or the configured theme again.
    fn preview_theme(
        &mut self,
        draft: Option<Box<dt_core::ui_themes::ThemeDraft>>,
        cx: &mut Context<Self>,
    ) {
        if draft == self.theme_preview {
            return;
        }
        self.theme_preview = draft;
        let theme = self.look(&self.config);
        if theme != self.theme {
            self.theme = theme;
            self.apply_panes(cx);
            self.sync_settings(cx);
            cx.notify();
        }
    }

    /// Reads the theme files again and repaints when they changed.
    fn reload_ui_themes(&mut self, cx: &mut Context<Self>) {
        let (themes, notice) = load_ui_themes();
        if themes == self.ui_themes && notice == self.theme_notice {
            return;
        }
        self.ui_themes = themes;
        self.theme_notice = notice;
        self.theme = self.look(&self.config);
        self.apply_panes(cx);
        self.sync_settings(cx);
        cx.notify();
    }

    /// Applies an edit from the UI and saves it.
    pub(crate) fn commit_config(&mut self, config: Config, cx: &mut Context<Self>) {
        if let Some(store) = &mut self.store {
            *store.config_mut() = config.clone();
            self.status = store.save().err().map(|error| error.to_string());
        }
        self.apply_config(config, cx);
    }

    /// The Config file page's "Save and apply": writes the text, then loads it at once, so the
    /// store's copy of the file is the new one before any other edit saves. The watcher's event
    /// for this write then finds the same configuration and only refreshes the page: it writes
    /// nothing, so it cannot start another reload.
    fn save_config_text(&mut self, text: &str, cx: &mut Context<Self>) {
        let Some(store) = &self.store else {
            return;
        };
        match dt_config::save_text(&store.path(), text) {
            Ok(()) => self.reload_config(cx),
            Err(error) => {
                self.status = Some(error.to_string());
                self.sync_settings(cx);
            }
        }
    }

    fn reload_config(&mut self, cx: &mut Context<Self>) {
        let Some(store) = &mut self.store else {
            return;
        };
        match store.reload() {
            Ok(()) => {
                self.status = store.protected_reason().map(protected_message);
                let config = store.config().clone();
                if config == self.config {
                    self.sync_settings(cx);
                } else {
                    self.apply_config(config, cx);
                }
            }
            Err(error) => {
                self.status = Some(dt_core::i18n::tr_with(
                    "{error}. The last valid settings stay active.",
                    &[("error", &error.to_string())],
                ));
                tracing::warn!(%error, "keeping the last valid configuration");
                self.sync_settings(cx);
            }
        }
    }

    fn watch_config(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(path) = self.store.as_ref().map(ConfigStore::path) else {
            return;
        };
        let Some(dir) = path.parent().map(PathBuf::from) else {
            return;
        };
        // The themes directory exists so it can be watched before the first theme is added.
        let themes = themes_dir();
        if let Err(error) = std::fs::create_dir_all(&themes) {
            tracing::warn!(%error, "custom UI themes reload is off");
        }
        let (changed, mut events) = unbounded::<Change>();
        let (config_file, themes_watched) = (path.clone(), themes.clone());
        let watcher =
            crate::file_watch::writes_only(move |event: notify::Result<notify::Event>| {
                let Ok(event) = event else {
                    return;
                };
                for file in &event.paths {
                    if let Some(change) = change_of(file, &config_file, &themes_watched) {
                        let _ = changed.unbounded_send(change);
                    }
                }
            });
        let mut watcher = match watcher {
            Ok(watcher) => watcher,
            Err(error) => {
                tracing::warn!(%error, "configuration hot reload is off");
                return;
            }
        };
        if let Err(error) = watcher.watch(&dir, RecursiveMode::NonRecursive) {
            tracing::warn!(%error, "configuration hot reload is off");
            return;
        }
        if themes.is_dir()
            && let Err(error) = watcher.watch(&themes, RecursiveMode::NonRecursive)
        {
            tracing::warn!(%error, "custom UI themes reload is off");
        }
        self.watcher = Some(watcher);
        cx.spawn_in(window, async move |this, cx| {
            while let Some(first) = events.next().await {
                cx.background_executor().timer(RELOAD_DEBOUNCE).await;
                let (mut config, mut themes) = (first == Change::Config, first == Change::Themes);
                while let Ok(change) = events.try_recv() {
                    config |= change == Change::Config;
                    themes |= change == Change::Themes;
                }
                let updated = this.update(cx, |this, cx| {
                    if themes {
                        this.reload_ui_themes(cx);
                    }
                    if config {
                        this.reload_config(cx);
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Opens settings at Profiles & connections, as Tabby's Manage profiles.
    pub(crate) fn open_settings_at_profiles(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(window, cx);
        if let Some((settings, _)) = &self.settings {
            settings.update(cx, |settings, cx| {
                settings.show_section(crate::settings_model::Section::Profiles, cx);
            });
        }
    }

    /// The palette's "Plugins: Install from repository": the Plugins page's installer.
    #[cfg(feature = "wasm")]
    pub(crate) fn open_settings_at_plugin_install(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_settings(window, cx);
        if let Some((settings, _)) = &self.settings {
            settings.update(cx, |settings, cx| settings.show_plugin_install(window, cx));
        }
        #[cfg(feature = "wasm")]
        self.sync_plugin_status(cx);
    }

    fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings_selected = true;
        if self.settings.is_some() {
            self.after_change(window, cx);
            return;
        }
        let (config, theme, status) = (self.config.clone(), self.theme, self.settings_status());
        let path = self
            .store
            .as_ref()
            .map_or_else(String::new, |store| store.path().display().to_string());
        let rows = self.module_rows();
        let builtin = self
            .profiles()
            .into_iter()
            .filter(|profile| profile.builtin)
            .map(|profile| crate::profiles_page::BuiltinProfile {
                id: profile.id,
                name: profile.name,
                command: profile.command,
            })
            .collect();
        let collapsed = self
            .store
            .as_ref()
            .map_or_else(Vec::new, |store| store.local().collapsed_groups.clone());
        let custom = self.ui_themes.clone();
        let settings = cx.new(|cx| {
            let mut settings =
                Settings::new(config, theme, path, rows, status, builtin, collapsed, cx);
            settings.set_custom_themes(custom, cx);
            settings
        });
        let events = cx.subscribe_in(&settings, window, Self::on_settings_event);
        self.settings = Some((settings, events));
        self.refresh_vault_rows(cx);
        self.after_change(window, cx);
    }

    /// Updates the Settings Vault page, if open.
    #[cfg_attr(not(feature = "vault"), allow(clippy::unused_self))]
    pub(crate) fn refresh_vault_rows(&self, cx: &mut Context<Self>) {
        #[cfg(feature = "vault")]
        if let Some((settings, _)) = &self.settings {
            let rows = self.vault_rows();
            settings.update(cx, |settings, cx| settings.set_vault_rows(rows, cx));
        }
        #[cfg(not(feature = "vault"))]
        let _ = cx;
    }

    /// Selects the settings tab or a terminal tab.
    pub(crate) fn select_settings(
        &mut self,
        selected: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.settings_selected = selected && self.settings.is_some();
        self.after_change(window, cx);
    }

    pub(crate) fn close_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.settings = None;
        self.settings_selected = false;
        // An open theme editor goes with the tab: the configured theme comes back.
        self.preview_theme(None, cx);
        // Settings was the window's last tab.
        if self.tabs.is_empty() {
            self.on_no_tabs(window, cx);
            return;
        }
        self.after_change(window, cx);
    }

    #[allow(clippy::too_many_lines, reason = "one arm per settings event")]
    fn on_settings_event(
        &mut self,
        _: &Entity<Settings>,
        event: &SettingsEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            SettingsEvent::Close => self.close_settings(window, cx),
            SettingsEvent::Changed(config) => {
                self.commit_config((**config).clone(), cx);
                #[cfg(feature = "sync")]
                self.schedule_auto_sync(window, cx);
            }
            SettingsEvent::PreviewTheme(draft) => self.preview_theme(draft.clone(), cx),
            SettingsEvent::ThemesChanged(config) => {
                // The new file is read before the configuration selects it: no frame falls
                // back to the color scheme in between.
                self.reload_ui_themes(cx);
                if **config != self.config {
                    self.commit_config((**config).clone(), cx);
                    #[cfg(feature = "sync")]
                    self.schedule_auto_sync(window, cx);
                }
            }
            #[cfg(feature = "sync")]
            SettingsEvent::SyncNow => {
                self.sync.quiet = false;
                self.run_sync(std::collections::BTreeMap::new(), window, cx);
            }
            #[cfg(feature = "sync")]
            SettingsEvent::SetSyncToken => {
                self.open_overlay(
                    PaletteKind::SyncToken,
                    Vec::new(),
                    String::new(),
                    window,
                    cx,
                );
            }
            #[cfg(feature = "sync")]
            SettingsEvent::SetSyncPassphrase => {
                self.open_overlay(
                    PaletteKind::SyncPassphrase,
                    Vec::new(),
                    String::new(),
                    window,
                    cx,
                );
            }
            #[cfg(feature = "sync")]
            SettingsEvent::SyncRestore => self.open_sync_restore(window, cx),
            #[cfg(not(feature = "sync"))]
            SettingsEvent::SyncNow
            | SettingsEvent::SyncRestore
            | SettingsEvent::SetSyncToken
            | SettingsEvent::SetSyncPassphrase => {}
            SettingsEvent::ToggleModule(id) => self.toggle_module(id, cx),
            #[cfg(feature = "harness")]
            SettingsEvent::HarnessActions(id, found) => {
                if !found.is_empty() {
                    self.remember_harnesses(found.clone());
                }
                self.harness_actions(id, window, cx);
            }
            SettingsEvent::RunProfile(id) => self.open_profile(id, window, cx),
            #[cfg(feature = "tabby-import")]
            SettingsEvent::ImportTabby => self.preview_tabby_import(window, cx),
            #[cfg(not(feature = "tabby-import"))]
            SettingsEvent::ImportTabby => {}
            #[cfg(feature = "updater")]
            SettingsEvent::CheckForUpdates => self.check_updates(true, window, cx),
            #[cfg(not(feature = "updater"))]
            SettingsEvent::CheckForUpdates => {}
            SettingsEvent::SetAiKey => {
                self.open_overlay(PaletteKind::AiKey, Vec::new(), String::new(), window, cx);
            }
            #[cfg(feature = "ssh")]
            SettingsEvent::SetSshPassword(target) => {
                self.password_to_save = Some(target.clone());
                self.open_overlay(
                    PaletteKind::SavePassword,
                    Vec::new(),
                    String::new(),
                    window,
                    cx,
                );
            }
            #[cfg(feature = "ssh")]
            SettingsEvent::ForgetSshPassword(target) => {
                let target = crate::ssh::editor_target(target);
                self.forget_password(&target, window, cx);
            }
            #[cfg(not(feature = "ssh"))]
            SettingsEvent::SetSshPassword(_) | SettingsEvent::ForgetSshPassword(_) => {}
            SettingsEvent::Collapsed(groups) => {
                if let Some(store) = &mut self.store {
                    store.local_mut().collapsed_groups.clone_from(groups);
                    let _ = store.save();
                }
            }
            #[cfg(feature = "vault")]
            SettingsEvent::Vault(action) => self.on_vault_action(action, window, cx),
            SettingsEvent::SaveConfigText(text) => self.save_config_text(text, cx),
            #[cfg(feature = "wasm")]
            SettingsEvent::InstallPlugin { url, reference } => {
                self.install_plugin(url.clone(), reference.clone(), window, cx);
            }
            #[cfg(feature = "wasm")]
            SettingsEvent::UpdatePlugin(dir) => self.update_plugin(dir.clone(), window, cx),
            #[cfg(feature = "wasm")]
            SettingsEvent::UninstallPlugin(dir) => {
                self.ask_uninstall_plugin(dir.clone(), window, cx);
            }
            #[cfg(feature = "wasm")]
            SettingsEvent::PluginPermissions(dir) => self.edit_plugin_permissions(dir, window, cx),
            #[cfg(feature = "wasm")]
            SettingsEvent::CancelPluginJob => self.cancel_plugin_job(cx),
            #[cfg(not(feature = "wasm"))]
            SettingsEvent::InstallPlugin { .. }
            | SettingsEvent::UpdatePlugin(_)
            | SettingsEvent::UninstallPlugin(_)
            | SettingsEvent::PluginPermissions(_)
            | SettingsEvent::CancelPluginJob => {}
        }
    }

    pub(crate) fn open_tab(
        &mut self,
        options: PaneOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let slot = self.spawn_slot(options, window, cx);
        self.tabs.add(Tab {
            tree: SplitTree::new(slot),
            custom_title: None,
            color: None,
            #[cfg(feature = "tmux")]
            tmux: None,
        });
        self.settings_selected = false;
        self.after_change(window, cx);
    }

    pub(crate) fn active_pane(&self) -> Option<Entity<TerminalPane>> {
        let tree = &self.tabs.active()?.tree;
        tree.get(tree.focused()?).map(|slot| slot.pane.clone())
    }

    pub(crate) fn active_cwd(&self, cx: &gpui::App) -> Option<PathBuf> {
        self.active_pane()?.read(cx).cwd().map(PathBuf::from)
    }

    /// Focuses the active pane and syncs the window title.
    pub(crate) fn after_change(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        // Real-key flows count tabs through this file.
        if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_TABS") {
            let _ = std::fs::write(path, self.tabs.len().to_string());
        }
        self.hotkeys.flush();
        self.schedule_save(cx);
        #[cfg(feature = "tmux")]
        self.tmux_sync_focus(cx);
        if let Some(pane) = self.active_pane() {
            let (focus, title) = {
                let pane = pane.read(cx);
                (pane.focus_handle(), pane.title().to_owned())
            };
            let title = self
                .tabs
                .active()
                .and_then(|tab| tab.custom_title.clone())
                .unwrap_or(title);
            let settings = self
                .settings
                .as_ref()
                .filter(|_| self.settings_selected)
                .map(|(settings, _)| settings);
            #[cfg(feature = "sftp")]
            let sftp = self
                .sftp
                .as_ref()
                .filter(|open| open.pane == pane.downgrade())
                .map(|open| open.panel.read(cx).focus_handle());
            #[cfg(not(feature = "sftp"))]
            let sftp: Option<gpui::FocusHandle> = None;
            let dialog = self
                .dialog
                .as_ref()
                .map(|(dialog, _)| dialog.read(cx).focus_handle());
            let picker = self
                .color_picker
                .as_ref()
                .map(|(picker, _)| picker.read(cx));
            if let Some((palette, _)) = &self.overlay {
                window.focus(&palette.read(cx).focus_handle());
            } else if let Some(picker) = picker {
                // The square or its hex field keeps the keyboard.
                if !picker.has_focus(window, cx) {
                    window.focus(&picker.focus_handle());
                }
            } else if let Some(dialog) = dialog {
                window.focus(&dialog);
            } else if let Some(settings) = settings {
                window.focus(&settings.read(cx).focus_handle(cx));
            } else if let Some(sftp) = sftp {
                window.focus(&sftp);
            } else {
                window.focus(&focus);
            }
            let title = if settings.is_some() {
                tr("Settings").to_owned()
            } else {
                title
            };
            window.set_window_title(&title);
        } else if let Some((settings, _)) =
            self.settings.as_ref().filter(|_| self.settings_selected)
        {
            // Settings is the window's only tab.
            if let Some((palette, _)) = &self.overlay {
                window.focus(&palette.read(cx).focus_handle());
            } else if let Some((dialog, _)) = &self.dialog {
                window.focus(&dialog.read(cx).focus_handle());
            } else {
                window.focus(&settings.read(cx).focus_handle(cx));
            }
            window.set_window_title(tr("Settings"));
        }
        cx.notify();
    }

    fn locate(&self, pane: &Entity<TerminalPane>) -> Option<(TabId, PaneId)> {
        self.tabs.iter().find_map(|(tab_id, tab)| {
            tab.tree
                .ids()
                .into_iter()
                .find(|id| tab.tree.get(*id).is_some_and(|slot| slot.pane == *pane))
                .map(|id| (tab_id, id))
        })
    }

    fn on_pane_event(
        &mut self,
        pane: &Entity<TerminalPane>,
        event: &PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "tmux")]
        if self.tmux_hidden_pane_event(pane, event, window, cx) {
            return;
        }
        let Some((tab_id, pane_id)) = self.locate(pane) else {
            return;
        };
        match event {
            PaneEvent::Notified { title, body } => {
                #[cfg(feature = "harness")]
                self.log_terminal_notice(pane, title, body);
                #[cfg(not(feature = "harness"))]
                let _ = (title, body);
            }
            PaneEvent::CommandFinished(output) => {
                #[cfg(feature = "wasm")]
                self.plugins_on_output(pane, output, window, cx);
                #[cfg(not(feature = "wasm"))]
                let _ = output;
            }
            PaneEvent::TitleChanged(title) => {
                let custom = self
                    .tabs
                    .get(tab_id)
                    .is_some_and(|tab| tab.custom_title.is_some());
                if !custom && self.active_pane().as_ref() == Some(pane) {
                    window.set_window_title(title);
                }
                cx.notify();
            }
            PaneEvent::Focused => {
                if let Some(tab) = self.tabs.get_mut(tab_id) {
                    tab.tree.focus(pane_id);
                }
                #[cfg(feature = "tmux")]
                self.tmux_sync_focus(cx);
                cx.notify();
            }
            PaneEvent::CloseRequested => self.close_pane(tab_id, pane_id, window, cx),
            PaneEvent::CwdChanged => self.schedule_save(cx),
            #[cfg(feature = "save-output")]
            PaneEvent::LogFailed { path, error } => self.log_failed(path, error, window, cx),
            PaneEvent::Exited => self.on_session_end(pane, tab_id, pane_id, window, cx),
            PaneEvent::ReconnectRequested => self.restart_connection(pane, window, cx),
            #[cfg(feature = "serial")]
            PaneEvent::RetryDue => self.reconnect(pane, window, cx),
            PaneEvent::Bar(button) => self.on_bar_button(pane, *button, window, cx),
            PaneEvent::PinToggled => {
                self.pin_toolbar.set(!self.pin_toolbar.get());
                for pane in self.all_panes() {
                    pane.update(cx, |_, cx| cx.notify());
                }
            }
            #[cfg(feature = "auto-sudo")]
            PaneEvent::SudoPrompt { target, generation } => {
                let (pane, generation) = (pane.downgrade(), *generation);
                self.load_password(
                    target.clone(),
                    window,
                    cx,
                    Box::new(move |_, saved, _, cx| {
                        if let (Some(password), Some(pane)) = (saved, pane.upgrade()) {
                            pane.update(cx, |pane, _| pane.offer_sudo(password, generation));
                        }
                    }),
                );
            }
        }
    }

    fn close_pane(
        &mut self,
        tab_id: TabId,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "tmux")]
        if self.tmux_close_pane(tab_id, pane_id, cx) {
            return;
        }
        let Some(tab) = self.tabs.get_mut(tab_id) else {
            return;
        };
        drop(tab.tree.close(pane_id));
        if tab.tree.is_empty() {
            drop(self.tabs.close(tab_id));
            if self.tabs.is_empty() {
                self.on_no_tabs(window, cx);
                return;
            }
        }
        self.after_change(window, cx);
    }

    /// Closes a pane by hand (the close-pane hotkey, the pane bar), asking first as closing a
    /// tab does when the pane holds an open SSH connection.
    pub(crate) fn request_close_pane(
        &mut self,
        tab_id: TabId,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "ssh")]
        {
            let live = self
                .tabs
                .get(tab_id)
                .and_then(|tab| tab.tree.get(pane_id))
                .is_some_and(|slot| slot.pane.read(cx).has_live_ssh());
            if crate::pane_bar::close_asks(self.config.ssh.warn_on_close, live) {
                let answer = window.prompt(
                    gpui::PromptLevel::Warning,
                    tr("Disconnect from the host?"),
                    None,
                    &[tr("Do not close"), tr("Disconnect")],
                    cx,
                );
                cx.spawn_in(window, async move |this, cx| {
                    if answer.await == Ok(1) {
                        let _ = this.update_in(cx, |this, window, cx| {
                            this.close_pane(tab_id, pane_id, window, cx);
                        });
                    }
                })
                .detach();
                return;
            }
        }
        self.close_pane(tab_id, pane_id, window, cx);
    }

    /// Tabby's "When a session ends": Close closes, Reconnect reconnects, Auto closes after a
    /// clean exit only, Keep leaves the tab with its end message.
    fn on_session_end(
        &mut self,
        pane: &Entity<TerminalPane>,
        tab_id: TabId,
        pane_id: PaneId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (profile_id, status, by_hand) = {
            let pane = pane.read(cx);
            (
                pane.profile_id().map(str::to_owned),
                pane.exit_status(),
                pane.closed_by_hand(),
            )
        };
        let behavior = profile_id
            .and_then(|id| self.config.profiles.iter().find(|p| p.id == id))
            // Panes without a saved profile, such as the default shell, behave as Tabby's
            // default "Auto": a clean exit closes the tab.
            .map_or(dt_config::SessionEnd::Auto, |p| p.behavior_on_session_end);
        #[cfg(feature = "serial")]
        let serial = pane.read(cx).serial_editor().is_some();
        #[cfg(not(feature = "serial"))]
        let serial = false;
        match crate::connection_bar::end_action(behavior, status, serial, by_hand) {
            EndAction::Close => self.close_pane(tab_id, pane_id, window, cx),
            EndAction::Reconnect => self.reconnect(pane, window, cx),
            // A serial port may be gone for a while: retry with backoff instead of at once.
            #[cfg(feature = "serial")]
            EndAction::Retry => pane.update(cx, TerminalPane::retry_later),
            _ => {}
        }
    }

    /// A click on a connection pane's toolbar.
    fn on_bar_button(
        &mut self,
        pane: &Entity<TerminalPane>,
        button: BarButton,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match button {
            BarButton::Reconnect | BarButton::Connect => self.restart_connection(pane, window, cx),
            BarButton::Disconnect => pane.update(cx, TerminalPane::disconnect),
            BarButton::Sftp => {
                // The click focused the pane, so the panel opens on its connection.
                self.after_change(window, cx);
                self.run_action("open-sftp", window, cx);
            }
            BarButton::Ports => self.show_ports(pane, window, cx),
        }
    }

    /// Tabby's `reconnect()`, the one path of every manual reconnect (key press, toolbar, tab
    /// menu, hotkeys): the session is stopped if it still runs, a pending automatic reconnect
    /// is dropped and the serial backoff reset (`TerminalPane::disconnect`), then the pane
    /// connects again through its usual reconnect path.
    pub(crate) fn restart_connection(
        &mut self,
        pane: &Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        pane.update(cx, TerminalPane::disconnect);
        self.reconnect(pane, window, cx);
    }

    /// The focused pane, when it holds a connection of `kind` (any kind for `None`).
    fn focused_connection(
        &self,
        kind: Option<ConnKind>,
        cx: &gpui::App,
    ) -> Option<Entity<TerminalPane>> {
        let pane = self.active_pane()?;
        let held = pane.read(cx).connection()?.kind;
        kind.is_none_or(|kind| kind == held).then_some(pane)
    }

    /// The forwarded ports of the pane's SSH profile, as Tabby's port forwarding list.
    fn show_ports(
        &mut self,
        pane: &Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let id = pane.read(cx).profile_id().map(str::to_owned);
        let ports = id
            .and_then(|id| self.profiles().into_iter().find(|p| p.id == id))
            .and_then(|profile| profile.ssh)
            .map_or_default(|ssh| ssh.forwarded_ports);
        let mut items: Vec<PaletteItem> = ports
            .iter()
            .map(|port| {
                let kind = match port.kind {
                    dt_config::ForwardKind::Local => "Local",
                    dt_config::ForwardKind::Remote => "Remote",
                    dt_config::ForwardKind::Dynamic => "Dynamic",
                };
                let target = if port.kind == dt_config::ForwardKind::Dynamic {
                    tr("SOCKS proxy").to_owned()
                } else {
                    format!("{}:{}", port.target_address, port.target_port)
                };
                PaletteItem {
                    id: String::new(),
                    title: format!("{} {}:{} \u{2192} {target}", tr(kind), port.host, port.port),
                    detail: None,
                }
            })
            .collect();
        if items.is_empty() {
            items.push(PaletteItem {
                id: String::new(),
                title: tr("No forwarded ports").to_owned(),
                detail: None,
            });
        }
        self.open_overlay(PaletteKind::ModulePick, items, String::new(), window, cx);
    }

    pub(crate) fn close_tab(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        #[cfg(feature = "tmux")]
        if self.tmux_close_tab(id, window, cx) {
            return;
        }
        #[cfg(feature = "ssh")]
        if self.config.ssh.warn_on_close && self.tab_has_live_ssh(id, cx) {
            Self::ask_close_connection(id, window, cx);
            return;
        }
        self.close_tab_now(id, window, cx);
    }

    /// Whether a pane of tab `id` holds an open SSH connection.
    #[cfg(feature = "ssh")]
    fn tab_has_live_ssh(&self, id: TabId, cx: &gpui::App) -> bool {
        self.tabs.get(id).is_some_and(|tab| {
            tab.tree
                .ids()
                .iter()
                .filter_map(|pane| tab.tree.get(*pane))
                .any(|slot| slot.pane.read(cx).has_live_ssh())
        })
    }

    /// Tabby's "Disconnect from the host?" question before closing a connected tab.
    #[cfg(feature = "ssh")]
    fn ask_close_connection(id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let answer = window.prompt(
            gpui::PromptLevel::Warning,
            tr("Disconnect from the host?"),
            None,
            &[tr("Do not close"), tr("Disconnect")],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(1) {
                let _ = this.update_in(cx, |this, window, cx| this.close_tab_now(id, window, cx));
            }
        })
        .detach();
    }

    fn close_tab_now(&mut self, id: TabId, window: &mut Window, cx: &mut Context<Self>) {
        let state = self.tabs.get(id).and_then(|tab| tab_state(tab, cx));
        if let Some(state) = state {
            self.closed.push(state);
        }
        drop(self.tabs.close(id));
        if self.tabs.is_empty() {
            self.on_no_tabs(window, cx);
            return;
        }
        self.after_change(window, cx);
    }

    /// The window's last terminal tab is gone: Settings, while open, stays as the window's tab.
    pub(crate) fn on_no_tabs(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match when_no_terminal_tab(
            self.settings.is_some(),
            self.config.appearance.last_tab_closes_window,
        ) {
            NoTerminalTab::ShowSettings => {
                self.settings_selected = true;
                self.after_change(window, cx);
            }
            NoTerminalTab::CloseWindow => self.close_window(window, cx),
            NoTerminalTab::OpenTab => self.open_tab(PaneOptions::default(), window, cx),
        }
    }

    /// Closes the window with its last tab; the next start opens no tab of this session.
    fn close_window(&mut self, window: &mut Window, cx: &gpui::App) {
        self.save_task = None;
        // With other windows open, the session goes on with them (see `release_session`).
        if !self.other_windows(cx).is_empty() {
            window.remove_window();
            return;
        }
        let cleared = SessionSnapshot {
            window: self.window_tracker.state(self.keep_position),
            ..SessionSnapshot::default()
        };
        if let Some(path) = &self.session_path
            && let Err(error) = cleared.save(path)
        {
            tracing::warn!(%error, "could not clear the session");
        }
        window.remove_window();
    }

    fn reopen_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(state) = self.closed.pop()
            && self.add_stored_tab(state, window, cx)
        {
            self.after_change(window, cx);
        }
    }

    /// Starts the panes of a stored tab. A profile that no longer exists falls back to the default shell.
    pub(crate) fn add_stored_tab(
        &mut self,
        state: TabState,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        // A tmux control client attaches to its session again; its windows become the tabs.
        #[cfg(feature = "tmux")]
        if let Some(attach) = &state.tmux {
            return self.restore_tmux_control(attach, window, cx);
        }
        let mut profiles: Option<Vec<Profile>> = None;
        let mut remote: Vec<(Profile, gpui::WeakEntity<TerminalPane>)> = Vec::new();
        let mut secret: Vec<(PaneOptions, Entity<TerminalPane>)> = Vec::new();
        let tree = SplitTree::from_layout(&state.layout, state.focused, |pane| {
            let cwd = pane.cwd.as_ref().map(PathBuf::from);
            let profile = pane.profile.as_ref().and_then(|id| {
                profiles
                    .get_or_insert_with(|| self.profiles())
                    .iter()
                    .find(|profile| profile.id == *id)
                    .cloned()
            });
            // A connection tab whose module is off stays closed in place, with the reason.
            if profile.is_none()
                && let Some(kind) = pane
                    .profile
                    .as_ref()
                    .and_then(|id| self.config.profiles.iter().find(|p| p.id == *id))
                    .and_then(dt_core::profile_selector::profile_kind)
                && !self.module_enabled(kind)
            {
                let options = PaneOptions {
                    waiting: Some(crate::modules::module_off_message(kind)),
                    profile_id: pane.profile.clone(),
                    ..PaneOptions::default()
                };
                return self.spawn_slot(options, window, cx);
            }
            // A Telnet tab reconnects at once: it has nothing to ask.
            #[cfg(feature = "telnet")]
            if let Some(options) = profile.as_ref().and_then(crate::telnet::options) {
                return self.spawn_slot(options, window, cx);
            }
            #[cfg(feature = "serial")]
            if let Some(options) = profile.as_ref().and_then(crate::serial::options) {
                return self.spawn_slot(options, window, cx);
            }
            // An SSH tab reopens and reconnects, as Tabby restores it.
            if let Some(profile) = profile.clone().filter(|_| cfg!(feature = "ssh"))
                && let Some(ssh) = &profile.ssh
            {
                let options = PaneOptions {
                    waiting: Some(dt_core::i18n::tr_with(
                        "Reconnecting to {target}...",
                        &[("target", &format!("{}@{}", ssh.user, ssh.host))],
                    )),
                    title: Some(profile.name.clone()),
                    fixed_title: profile.disable_dynamic_title,
                    clear_on_connect: profile.clear_on_connect,
                    profile_id: Some(profile.id.clone()),
                    reconnectable: true,
                    connection: crate::connection_bar::connection(&profile),
                    ..PaneOptions::default()
                };
                let slot = self.spawn_slot(options, window, cx);
                remote.push((profile, slot.pane.downgrade()));
                return slot;
            }
            let profile = profile.filter(|profile| profile.ssh.is_none());
            let options = profile.map_or_else(
                || PaneOptions {
                    cwd: cwd.clone(),
                    ..PaneOptions::default()
                },
                |profile| profile_options(profile, cwd.clone()),
            );
            if crate::secret_env::has_secrets(&options.env) {
                let slot = self.spawn_slot(waiting_options(&options), window, cx);
                secret.push((options, slot.pane.clone()));
                return slot;
            }
            self.spawn_slot(options, window, cx)
        });
        let Some(tree) = tree else {
            return false;
        };
        self.tabs.add(Tab {
            tree,
            custom_title: state.title,
            color: state.color,
            #[cfg(feature = "tmux")]
            tmux: None,
        });
        for (options, pane) in secret {
            self.start_with_secrets(options, &pane, window, cx);
        }
        #[cfg(feature = "ssh")]
        for (profile, pane) in remote {
            self.queue_ssh(profile, Some(pane), window, cx);
        }
        #[cfg(not(feature = "ssh"))]
        drop(remote);
        true
    }

    /// Saves the session now and gives up its lock, for a process that takes over (the restart
    /// after an update). This window then saves nothing more.
    #[cfg(feature = "updater")]
    pub(crate) fn hand_over_session(&mut self, cx: &mut Context<Self>) {
        self.save_task = None;
        if let Some(path) = self.session_path.take()
            && let Err(error) = self.session_snapshot(cx).save(&path)
        {
            tracing::warn!(%error, "could not save the session");
        }
        drop(self.session_lock.take());
    }

    fn restore_session(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(path) = self.session_path.clone() else {
            return false;
        };
        let snapshot = SessionSnapshot::load(&path);
        for state in snapshot.tabs {
            self.add_stored_tab(state, window, cx);
        }
        Self::reopen_windows(snapshot.windows, cx);
        if self.tabs.is_empty() {
            return false;
        }
        self.tabs.activate_index(snapshot.active);
        self.after_change(window, cx);
        true
    }

    /// The session file's content: this window's tabs, then the app's other windows.
    pub(crate) fn session_snapshot(&self, cx: &gpui::App) -> SessionSnapshot {
        SessionSnapshot {
            windows: self.other_sessions(cx),
            ..self.own_snapshot(cx)
        }
    }

    /// The tabs as the session file keeps them. A tmux control client is one entry, however
    /// many windows it shows; `active` points at the entry of the tab shown.
    pub(crate) fn own_snapshot(&self, cx: &gpui::App) -> SessionSnapshot {
        let shown = self.tabs.active_id();
        let mut tabs: Vec<TabState> = Vec::new();
        let mut active = 0;
        // Each control client's entry: its id and its index in `tabs`.
        let mut clients: Vec<(u64, usize)> = Vec::new();
        for (id, tab) in self.tabs.iter() {
            let index = match self.saved_tmux(tab, cx) {
                Some((client, state)) => {
                    if let Some((_, index)) = clients.iter().find(|(own, _)| *own == client) {
                        Some(*index)
                    } else {
                        clients.push((client, tabs.len()));
                        tabs.push(state);
                        Some(tabs.len() - 1)
                    }
                }
                None if tab.is_saved() => tab_state(tab, cx).map(|state| {
                    tabs.push(state);
                    tabs.len() - 1
                }),
                None => None,
            };
            if Some(id) == shown
                && let Some(index) = index
            {
                active = index;
            }
        }
        SessionSnapshot {
            active,
            tabs,
            window: self.window_tracker.state(self.keep_position),
            ..SessionSnapshot::default()
        }
    }

    #[cfg(feature = "tmux")]
    fn saved_tmux(&self, tab: &Tab, cx: &gpui::App) -> Option<(u64, TabState)> {
        self.tmux_saved(tab, cx)
    }

    #[cfg(not(feature = "tmux"))]
    #[allow(clippy::unused_self)]
    const fn saved_tmux(&self, _: &Tab, _: &gpui::App) -> Option<(u64, TabState)> {
        None
    }

    /// Saves shortly after the last change, off the UI thread. An idle window schedules nothing.
    pub(crate) fn schedule_save(&mut self, cx: &mut Context<Self>) {
        if self.session_path.is_none() {
            // The session's owner keeps this window's tabs too.
            if self.secondary {
                Self::save_soon(cx);
            }
            return;
        }
        self.save_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SESSION_DEBOUNCE).await;
            let Ok(Some((snapshot, path))) = this.update(cx, |this, cx| {
                this.session_path
                    .clone()
                    .map(|path| (this.session_snapshot(cx), path))
            }) else {
                return;
            };
            let saved = cx
                .background_spawn(async move { snapshot.save(&path) })
                .await;
            if let Err(error) = saved {
                tracing::warn!(%error, "could not save the session");
            }
        }));
    }

    pub(crate) fn dismiss_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.welcome = false;
        let mut config = self.config.clone();
        config.general.enable_welcome_tab = false;
        self.commit_config(config, cx);
        self.after_change(window, cx);
    }

    fn split(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        self.split_pane(None, direction, window, cx);
    }

    /// Splits pane `target` of the active tab, else its focused pane. The new pane starts in
    /// the working directory of the focused pane, as a split from the keyboard.
    pub(crate) fn split_pane(
        &mut self,
        target: Option<PaneId>,
        direction: Direction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "tmux")]
        if self.tmux_split(target, direction, cx) {
            return;
        }
        let cwd = self.active_cwd(cx);
        let options = PaneOptions {
            cwd,
            ..PaneOptions::default()
        };
        let slot = self.spawn_slot(options, window, cx);
        if let Some(tab) = self.tabs.active_mut()
            && let Some(target) = target.or_else(|| tab.tree.focused())
        {
            tab.tree.split(target, direction, slot);
        }
        self.after_change(window, cx);
    }

    fn focus_pane(&mut self, direction: Direction, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.active_mut() {
            tab.tree.focus_direction(direction);
        }
        self.after_change(window, cx);
    }

    fn resize_focused(
        &mut self,
        direction: Direction,
        grow: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let step = self.config.terminal.pane_resize_step;
        if let Some(tab) = self.tabs.active_mut()
            && let Some(focused) = tab.tree.focused()
        {
            let delta = if grow { step } else { -step };
            let opposite = match direction {
                Direction::Right => Direction::Left,
                Direction::Left => Direction::Right,
                Direction::Down => Direction::Up,
                Direction::Up => Direction::Down,
            };
            if !tab.tree.resize(focused, direction, delta) {
                tab.tree.resize(focused, opposite, delta);
            }
        }
        #[cfg(feature = "tmux")]
        if let Some(focused) = self.tabs.active().and_then(|tab| tab.tree.focused()) {
            self.tmux_pane_resized(focused, cx);
        }
        self.after_change(window, cx);
    }

    fn zoom(&mut self, size: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.font_size = size.clamp(MIN_FONT_SIZE, MAX_FONT_SIZE);
        self.apply_panes(cx);
        self.after_change(window, cx);
    }

    #[allow(clippy::too_many_lines, reason = "one flat table of actions")]
    pub(crate) fn run_action(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let cycle = self.config.appearance.cycle_tabs;
        match id {
            "toggle-window" => self.toggle_window(window, cx),
            "restart-ssh-session" | "restart-telnet-session" | "restart-serial-session" => {
                // Tabby's restart hotkeys act on the focused pane only when it is that kind.
                let kind = [ConnKind::Ssh, ConnKind::Telnet, ConnKind::Serial]
                    .into_iter()
                    .find(|kind| kind.restart_action() == id);
                if let Some(pane) = kind.and_then(|kind| self.focused_connection(Some(kind), cx)) {
                    self.restart_connection(&pane, window, cx);
                }
            }
            "reconnect-tab" => {
                if let Some(pane) = self.focused_connection(None, cx) {
                    self.restart_connection(&pane, window, cx);
                    pane.update(cx, |pane, _| pane.show_line(tr("Reconnect")));
                }
            }
            "disconnect-tab" => {
                if let Some(pane) = self.focused_connection(None, cx) {
                    pane.update(cx, |pane, cx| {
                        pane.disconnect(cx);
                        pane.show_line(tr("Disconnect"));
                    });
                }
            }
            "open-sftp"
            | "sftp-refresh"
            | "sftp-upload-files"
            | "sftp-upload-folder"
            | "sftp-create-directory"
            | "sftp-elevate"
            | "sftp-edit" => {
                #[cfg(feature = "sftp")]
                self.run_sftp_action(id, window, cx);
            }
            // A new tab beside a tmux window is a new tmux window.
            #[cfg(feature = "tmux")]
            "new-tab" if self.tmux_new_window() => {}
            "new-tab"
                if self
                    .config
                    .terminal
                    .default_profile
                    .as_ref()
                    .is_some_and(|id| self.profiles().iter().any(|p| &p.id == id)) =>
            {
                // Tabby opens new tabs with the default profile.
                if let Some(id) = self.config.terminal.default_profile.clone() {
                    self.open_profile(&id, window, cx);
                }
            }
            "new-tab" | "duplicate-tab" => {
                let cwd = self.active_cwd(cx);
                self.open_tab(
                    PaneOptions {
                        cwd,
                        ..PaneOptions::default()
                    },
                    window,
                    cx,
                );
            }
            "close-tab" => {
                if let Some(active) = self.tabs.active_id() {
                    self.close_tab(active, window, cx);
                }
            }
            "close-pane" => {
                if let Some(active) = self.tabs.active_id()
                    && let Some(focused) = self.tabs.active().and_then(|tab| tab.tree.focused())
                {
                    self.request_close_pane(active, focused, window, cx);
                }
            }
            "reopen-tab" => self.reopen_tab(window, cx),
            "next-tab" => {
                self.tabs.next(cycle);
                self.after_change(window, cx);
            }
            "previous-tab" => {
                self.tabs.previous(cycle);
                self.after_change(window, cx);
            }
            "toggle-last-tab" => {
                self.tabs.toggle_last();
                self.after_change(window, cx);
            }
            "move-tab-left" => {
                self.tabs.move_active(-1);
                self.schedule_save(cx);
                cx.notify();
            }
            "move-tab-right" => {
                self.tabs.move_active(1);
                self.schedule_save(cx);
                cx.notify();
            }
            "split-right" => self.split(Direction::Right, window, cx),
            "split-left" => self.split(Direction::Left, window, cx),
            "split-top" => self.split(Direction::Up, window, cx),
            "split-bottom" => self.split(Direction::Down, window, cx),
            "pane-nav-left" => self.focus_pane(Direction::Left, window, cx),
            "pane-nav-right" => self.focus_pane(Direction::Right, window, cx),
            "pane-nav-up" => self.focus_pane(Direction::Up, window, cx),
            "pane-nav-down" => self.focus_pane(Direction::Down, window, cx),
            "pane-nav-next" | "pane-nav-previous" => {
                if let Some(tab) = self.tabs.active_mut() {
                    if id == "pane-nav-next" {
                        tab.tree.focus_next();
                    } else {
                        tab.tree.focus_previous();
                    }
                }
                self.after_change(window, cx);
            }
            "pane-maximize" => {
                if let Some(tab) = self.tabs.active_mut() {
                    tab.tree.toggle_maximize();
                }
                self.after_change(window, cx);
            }
            "pane-increase-horizontal" => self.resize_focused(Direction::Right, true, window, cx),
            "pane-decrease-horizontal" => self.resize_focused(Direction::Right, false, window, cx),
            "pane-increase-vertical" => self.resize_focused(Direction::Down, true, window, cx),
            "pane-decrease-vertical" => self.resize_focused(Direction::Down, false, window, cx),
            "zoom-in" => self.zoom(self.font_size + 1.0, window, cx),
            "zoom-out" => self.zoom(self.font_size - 1.0, window, cx),
            "reset-zoom" => self.zoom(self.config.terminal.font_size, window, cx),
            "toggle-fullscreen" => window.toggle_fullscreen(),
            "settings" => self.open_settings(window, cx),
            #[cfg(feature = "sync")]
            "sync-now" => {
                self.sync.quiet = false;
                self.run_sync(std::collections::BTreeMap::new(), window, cx);
            }
            "command-selector" => self.open_commands(window, cx),
            "profile-selector" => self.open_profiles(window, cx),
            "rename-tab" => {
                let query = self
                    .tabs
                    .active()
                    .and_then(|tab| tab.custom_title.clone())
                    .unwrap_or_default();
                self.open_overlay(PaletteKind::Rename, Vec::new(), query, window, cx);
            }
            other => {
                if let Some(number) = other
                    .strip_prefix("tab-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if self.tabs.activate_index(number.saturating_sub(1)) {
                        self.after_change(window, cx);
                    }
                } else if let Some(number) = other
                    .strip_prefix("pane-nav-")
                    .and_then(|n| n.parse::<usize>().ok())
                {
                    if let Some(tab) = self.tabs.active_mut()
                        && let Some(&pane) = tab.tree.ids().get(number.saturating_sub(1))
                    {
                        tab.tree.focus(pane);
                    }
                    self.after_change(window, cx);
                } else if let Some(pane) = self.active_pane() {
                    let handled = pane.update(cx, |pane, cx| pane.run_action(other, window, cx));
                    if !handled {
                        tracing::debug!(action = other, "action not available yet");
                    }
                }
            }
        }
    }

    pub(crate) fn open_overlay(
        &mut self,
        kind: PaletteKind,
        items: Vec<PaletteItem>,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let theme = self.theme;
        let palette = cx.new(|cx| Palette::new(kind, items, query, theme, cx));
        let events = cx.subscribe_in(&palette, window, Self::on_palette_event);
        window.focus(&palette.read(cx).focus_handle());
        crate::palette::cover(
            &mut self.overlay,
            (palette, events),
            &mut self.covered_overlays,
            |(old, _)| old.read(cx).kind.awaits_answer(),
        );
        cx.notify();
    }

    /// Shows again the question the closed overlay covered, if any.
    fn uncover_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if crate::palette::uncover(&mut self.overlay, &mut self.covered_overlays)
            && let Some((palette, _)) = &self.overlay
        {
            window.focus(&palette.read(cx).focus_handle());
            cx.notify();
        }
    }

    /// Closes the overlays of `kind`, on screen or covered, when their question is gone.
    #[cfg_attr(not(feature = "mcp-server"), allow(dead_code))]
    pub(crate) fn drop_overlays(
        &mut self,
        kind: PaletteKind,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.covered_overlays
            .retain(|(palette, _)| palette.read(cx).kind != kind);
        if self
            .overlay
            .as_ref()
            .is_some_and(|(palette, _)| palette.read(cx).kind == kind)
        {
            self.overlay = None;
            self.uncover_overlay(window, cx);
            self.after_change(window, cx);
        }
    }

    fn open_commands(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let items = actions()
            .iter()
            .filter(|action| {
                !NOT_IN_PALETTE.contains(&action.id)
                    && crate::modules::action_module(action.id)
                        .is_none_or(|module| self.module_enabled(module))
                    && !action.id.starts_with("tab-")
                    && action
                        .id
                        .strip_prefix("pane-nav-")
                        .is_none_or(|rest| rest.parse::<u8>().is_err())
                    && !action.id.contains("word")
                    && !action.id.contains("delete")
            })
            .map(|action| PaletteItem {
                id: action.id.to_owned(),
                title: tr(action.title).to_owned(),
                detail: action.keys.first().map(|key| (*key).to_owned()),
            })
            .collect::<Vec<_>>();
        let mut items = items;
        if let Some(registry) = &self.modules {
            items.extend(registry.commands().into_iter().map(|command| PaletteItem {
                id: format!("{MODULE_PREFIX}{}", command.id),
                title: tr(command.title).to_owned(),
                detail: None,
            }));
        }
        #[cfg(feature = "wasm")]
        items.extend(self.plugin_commands());
        self.open_overlay(PaletteKind::Commands, items, String::new(), window, cx);
    }

    /// Reconnects a closed connection pane with its profile, as Tabby does on a key press.
    #[cfg_attr(
        not(any(feature = "ssh", feature = "telnet", feature = "serial")),
        allow(clippy::unused_self)
    )]
    fn reconnect(
        &mut self,
        pane: &Entity<TerminalPane>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "telnet")]
        {
            let id = pane.read(cx).profile_id().map(str::to_owned);
            let telnet = id.and_then(|id| {
                self.profiles()
                    .into_iter()
                    .find(|profile| profile.id == id)
                    .and_then(|profile| profile.telnet)
            });
            if let Some(telnet) = telnet {
                let connector = crate::telnet::connector(&telnet);
                pane.update(cx, |pane, cx| {
                    pane.show_line(tr("Reconnecting..."));
                    pane.connect(connector, cx);
                });
                return;
            }
        }
        #[cfg(feature = "serial")]
        {
            let id = pane.read(cx).profile_id().map(str::to_owned);
            let serial = id.and_then(|id| {
                self.profiles()
                    .into_iter()
                    .find(|profile| profile.id == id)
                    .and_then(|profile| profile.serial)
            });
            if let Some(serial) = serial {
                let editor = crate::serial::reuse_editor(&serial, pane.read(cx).serial_editor());
                let connector = crate::serial::connector(&serial, editor.clone());
                pane.update(cx, |pane, cx| {
                    pane.set_serial_editor(editor);
                    pane.show_line(tr("Reconnecting..."));
                    pane.connect(connector, cx);
                });
                return;
            }
        }
        #[cfg(feature = "ssh")]
        self.reconnect_ssh(pane, window, cx);
        #[cfg(not(feature = "ssh"))]
        let _ = (pane, window, cx);
    }

    pub(crate) fn profiles(&self) -> Vec<Profile> {
        let mut profiles = all_profiles(&self.config, detect_shells(&system_probe()));
        // Connection profiles open only when their module is built in and on.
        profiles.retain(|profile| {
            if profile.ssh.is_some() {
                cfg!(feature = "ssh") && self.module_enabled("ssh")
            } else if profile.telnet.is_some() {
                cfg!(feature = "telnet") && self.module_enabled("telnet")
            } else if profile.serial.is_some() {
                cfg!(feature = "serial") && self.module_enabled("serial")
            } else {
                !profile.command.is_empty()
            }
        });
        profiles
    }

    pub(crate) fn open_profile(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(profile) = self.profiles().into_iter().find(|profile| profile.id == id) else {
            return;
        };
        #[cfg(feature = "telnet")]
        if let Some(options) = crate::telnet::options(&profile) {
            self.open_tab(options, window, cx);
            return;
        }
        #[cfg(feature = "serial")]
        if let Some(options) = crate::serial::options(&profile) {
            self.open_tab(options, window, cx);
            return;
        }
        #[cfg(feature = "ssh")]
        if profile.ssh.is_some() {
            self.begin_ssh(profile, window, cx);
            return;
        }
        let cwd = self.active_cwd(cx);
        let options = profile_options(profile, cwd);
        if crate::secret_env::has_secrets(&options.env) {
            // The tab opens at once and its shell starts when the secrets are read.
            self.open_tab(waiting_options(&options), window, cx);
            if let Some(pane) = self.active_pane() {
                self.start_with_secrets(options, &pane, window, cx);
            }
            return;
        }
        self.open_tab(options, window, cx);
    }

    #[allow(clippy::too_many_lines, reason = "one arm per palette kind")]
    fn on_palette_event(
        &mut self,
        palette: &Entity<Palette>,
        event: &PaletteEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let kind = palette.read(cx).kind;
        self.overlay = None;
        match (event, kind) {
            (PaletteEvent::Chosen(id), PaletteKind::Commands) => {
                if let Some(command) = id.strip_prefix(MODULE_PREFIX) {
                    self.run_module_command(command, window, cx);
                } else if let Some(command) = id.strip_prefix("plugin:") {
                    #[cfg(feature = "wasm")]
                    self.run_plugin_command(command, window, cx);
                    #[cfg(not(feature = "wasm"))]
                    let _ = command;
                } else {
                    self.run_action(id, window, cx);
                }
            }
            (PaletteEvent::Chosen(id), PaletteKind::ModulePick) => {
                let text = id
                    .parse::<usize>()
                    .ok()
                    .and_then(|index| self.module_picks.get(index).cloned());
                self.module_picks.clear();
                if let Some(text) = text {
                    self.send_text(text, cx);
                }
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Chosen(id), PaletteKind::SshTrust) => self.on_ssh_trust(id, window, cx),
            #[cfg(feature = "mcp-server")]
            (PaletteEvent::Chosen(id), PaletteKind::McpApproval) => {
                self.on_mcp_approval(id, window, cx);
            }
            #[cfg(feature = "mcp-server")]
            (PaletteEvent::Dismissed, PaletteKind::McpApproval) => {
                self.on_mcp_approval("", window, cx);
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Text(text), PaletteKind::SavePassword) => {
                if let Some(target) = self.password_to_save.take() {
                    let target = crate::ssh::editor_target(&target);
                    self.remember_password(
                        &target,
                        zeroize::Zeroizing::new(text.clone()),
                        window,
                        cx,
                    );
                }
            }
            (PaletteEvent::Dismissed, PaletteKind::SavePassword) => self.password_to_save = None,
            #[cfg(feature = "sync")]
            (PaletteEvent::Text(text), PaletteKind::SyncToken) => {
                let value = zeroize::Zeroizing::new(text.trim().to_owned());
                self.store_secret(crate::sync_ui::TOKEN_KEY.to_owned(), value, window, cx);
            }
            #[cfg(feature = "sync")]
            (PaletteEvent::Text(text), PaletteKind::SyncPassphrase) => {
                let value = zeroize::Zeroizing::new(text.clone());
                self.store_secret(crate::sync_ui::PASSPHRASE_KEY.to_owned(), value, window, cx);
            }
            (PaletteEvent::Chosen(id), PaletteKind::TabColor)
                if id == crate::tab_menu::CUSTOM_COLOR =>
            {
                self.open_color_picker(window, cx);
            }
            (PaletteEvent::Chosen(id), PaletteKind::TabColor) => {
                if let Some(tab) = self.color_tab.take().and_then(|tab| self.tabs.get_mut(tab)) {
                    tab.color = (!id.is_empty()).then(|| id.clone());
                }
                self.after_change(window, cx);
            }
            (PaletteEvent::Dismissed, PaletteKind::TabColor) => self.color_tab = None,
            #[cfg(feature = "tabby-import")]
            (PaletteEvent::Chosen(id), PaletteKind::TabbyImport) => {
                if id == "apply" {
                    self.apply_tabby_import(window, cx);
                } else {
                    self.tabby_plan = None;
                }
            }
            #[cfg(feature = "tabby-import")]
            (PaletteEvent::Dismissed, PaletteKind::TabbyImport) => self.tabby_plan = None,
            #[cfg(feature = "tabby-import")]
            (PaletteEvent::Chosen(id), PaletteKind::TabbyPasswords) => match id.as_str() {
                "vault" => self.ask_tabby_vault_passphrase(window, cx),
                "keychain" => self.import_tabby_keychain(window, cx),
                _ => self.tabby_passwords = None,
            },
            #[cfg(feature = "tabby-import")]
            (PaletteEvent::Dismissed, PaletteKind::TabbyPasswords) => self.tabby_passwords = None,
            #[cfg(feature = "tabby-import")]
            (PaletteEvent::Text(text), PaletteKind::TabbyVaultPassphrase) => {
                self.on_tabby_vault_passphrase(zeroize::Zeroizing::new(text.clone()), window, cx);
            }
            #[cfg(feature = "tabby-import")]
            (PaletteEvent::Dismissed, PaletteKind::TabbyVaultPassphrase) => {
                self.show_tabby_passwords(None, window, cx);
            }
            #[cfg(feature = "workspaces")]
            (PaletteEvent::Text(text), PaletteKind::WorkspaceName) => {
                self.save_workspace(text, window, cx);
            }
            #[cfg(feature = "workspaces")]
            (PaletteEvent::Chosen(id), PaletteKind::WorkspaceOpen) => {
                self.open_workspace(id, window, cx);
            }
            #[cfg(feature = "workspaces")]
            (PaletteEvent::Chosen(id), PaletteKind::WorkspaceDelete) => {
                let _ = std::fs::remove_file(id);
            }
            #[cfg(feature = "tmux")]
            (PaletteEvent::Chosen(id), PaletteKind::TmuxPick) => {
                self.attach_tmux(id, window, cx);
            }
            #[cfg(feature = "tmux")]
            (PaletteEvent::Text(name), PaletteKind::TmuxName) => {
                self.new_tmux(name, window, cx);
            }
            #[cfg(feature = "docker")]
            (PaletteEvent::Chosen(id), PaletteKind::DockerPick) => {
                self.open_guest(id, window, cx);
            }
            #[cfg(feature = "harness")]
            (PaletteEvent::Chosen(id), PaletteKind::HarnessPick) => {
                self.harness_actions(id, window, cx);
            }
            #[cfg(feature = "harness")]
            (PaletteEvent::Chosen(id), PaletteKind::HarnessAction) => {
                self.on_harness_action(id, window, cx);
            }
            #[cfg(feature = "sync")]
            (PaletteEvent::Chosen(id), PaletteKind::SyncRestore) => {
                self.ask_sync_restore(id, window, cx);
            }
            #[cfg(feature = "ai")]
            (PaletteEvent::Text(text), PaletteKind::AiKey) => {
                self.save_ai_key(zeroize::Zeroizing::new(text.clone()), window, cx);
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Text(text), PaletteKind::SshUser) => self.on_ssh_user(text, window, cx),
            #[cfg(feature = "ssh")]
            (PaletteEvent::Dismissed, PaletteKind::SshUser) => {
                self.user_for = None;
                self.ssh_queue.user_command = None;
                #[cfg(feature = "tmux")]
                {
                    self.ssh_queue.next_control = None;
                }
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Text(text), PaletteKind::Password) => {
                let remember = palette.read(cx).remember;
                self.on_ssh_password(text, remember, window, cx);
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Text(text), PaletteKind::SshPrompt | PaletteKind::SshPromptShown) => {
                self.on_ssh_prompt_answer(text, window, cx);
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Dismissed, PaletteKind::SshPrompt | PaletteKind::SshPromptShown) => {
                self.on_ssh_prompt_dismissed(window, cx);
            }
            #[cfg(feature = "ssh")]
            (PaletteEvent::Text(text), PaletteKind::JumpPassword) => {
                self.on_jump_password(text, window, cx);
            }
            (
                PaletteEvent::Dismissed,
                PaletteKind::SshTrust | PaletteKind::Password | PaletteKind::JumpPassword,
            ) => {
                #[cfg(feature = "ssh")]
                self.cancel_ssh(window, cx);
            }
            #[cfg(feature = "vault")]
            (PaletteEvent::Text(text), PaletteKind::VaultUnlock) => {
                let remember = palette.read(cx).remember_index;
                self.on_vault_passphrase(text, remember, window, cx);
            }
            #[cfg(feature = "vault")]
            (PaletteEvent::Dismissed, PaletteKind::VaultUnlock) => {
                self.on_vault_unlock_cancelled(window, cx);
            }
            #[cfg(feature = "vault")]
            (PaletteEvent::Text(text), PaletteKind::VaultNew) => {
                self.on_vault_new_passphrase(text, window, cx);
            }
            #[cfg(feature = "vault")]
            (PaletteEvent::Dismissed, PaletteKind::VaultNew) => {
                self.on_vault_setup_cancelled(window, cx);
            }
            #[cfg(feature = "sftp")]
            (PaletteEvent::Chosen(id), PaletteKind::SftpChoice) => {
                self.on_sftp_choice(id, window, cx);
            }
            #[cfg(feature = "sftp")]
            (PaletteEvent::Text(text), PaletteKind::SftpNewDirectory) => {
                self.on_sftp_directory_name(text, window, cx);
            }
            #[cfg(feature = "sftp")]
            (PaletteEvent::Chosen(id), PaletteKind::Transfers) => self.on_transfer_chosen(id),
            #[cfg(feature = "sftp")]
            (PaletteEvent::Text(text), PaletteKind::SudoPassword) => {
                self.on_sudo_password(text, window, cx);
            }
            #[cfg(feature = "sftp")]
            (PaletteEvent::Dismissed, PaletteKind::SudoPassword) => self.sudo_session = None,
            #[cfg(feature = "vault")]
            (PaletteEvent::Chosen(id), PaletteKind::VaultErase) => {
                self.on_vault_erase(id, window, cx);
            }
            #[cfg(feature = "vault")]
            (PaletteEvent::Chosen(id), PaletteKind::VaultSecret) => {
                self.on_vault_secret(id, window, cx);
            }
            #[cfg(feature = "tmux")]
            (PaletteEvent::Text(text), PaletteKind::Rename) if self.tmux_rename(text) => {}
            (PaletteEvent::Text(text), PaletteKind::Rename) => {
                if let Some(tab) = self.tabs.active_mut() {
                    tab.custom_title = (!text.is_empty()).then(|| text.clone());
                }
            }
            _ => {}
        }
        self.uncover_overlay(window, cx);
        self.after_change(window, cx);
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Escape drops a held pane where it was.
        if event.keystroke.key == "escape" && self.cancel_pane_drag(cx) {
            cx.stop_propagation();
            return;
        }
        if self.on_tab_menu_key(event, window, cx) {
            return;
        }
        if self.overlay.is_some()
            || self.color_picker.is_some()
            || self.selector.is_some()
            || (self.settings.is_some() && self.settings_selected)
        {
            return;
        }
        if self.dialog.is_some() {
            return;
        }
        let Some(pane) = self.active_pane() else {
            return;
        };
        if pane.read(cx).is_composing() {
            return;
        }
        match self.hotkeys.press(to_chord(&event.keystroke)) {
            // Undocked and with Tabby's default chord, Ctrl-Space stays the terminal's NUL.
            HotkeyResult::Matched(id) if id == "toggle-window" && !self.quake_enabled() => {}
            // The keys of a module that is off reach the terminal.
            HotkeyResult::Matched(id)
                if crate::modules::action_module(&id)
                    .is_some_and(|module| !self.module_enabled(module)) => {}
            HotkeyResult::Matched(id) => {
                cx.stop_propagation();
                self.run_action(&id, window, cx);
            }
            HotkeyResult::Pending => cx.stop_propagation(),
            HotkeyResult::Passthrough(chords) => {
                // The last key continues to the pane through normal dispatch.
                if let Some((_, held)) = chords.split_last()
                    && !held.is_empty()
                {
                    pane.update(cx, |pane, cx| {
                        for chord in held {
                            pane.send_chord(chord, cx);
                        }
                    });
                }
            }
        }
    }

    fn on_divider_down(
        &mut self,
        pane: PaneId,
        direction: Direction,
        event: &MouseDownEvent,
        cx: &mut Context<Self>,
    ) {
        self.divider = Some(DividerDrag {
            pane,
            direction,
            last: event.position,
        });
        cx.stop_propagation();
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.on_pane_drag_move(event, window, cx) {
            return;
        }
        let Some(mut drag) = self.divider else {
            return;
        };
        let bounds = self.content.get();
        let (moved, size) = match drag.direction {
            Direction::Left | Direction::Right => (
                f32::from(event.position.x - drag.last.x),
                f32::from(bounds.size.width),
            ),
            Direction::Up | Direction::Down => (
                f32::from(event.position.y - drag.last.y),
                f32::from(bounds.size.height),
            ),
        };
        if let Some(tab) = self.tabs.active_mut()
            && let Some(extent) = tab.tree.resize_extent(drag.pane, drag.direction)
            && size > 0.0
        {
            let sign = if matches!(drag.direction, Direction::Left | Direction::Up) {
                -1.0
            } else {
                1.0
            };
            tab.tree
                .resize(drag.pane, drag.direction, sign * moved / (size * extent));
        }
        drag.last = event.position;
        self.divider = Some(drag);
        cx.notify();
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.on_pane_drag_up(event, window, cx) {
            return;
        }
        if let Some(drag) = self.divider.take() {
            #[cfg(feature = "tmux")]
            self.tmux_pane_resized(drag.pane, cx);
            #[cfg(not(feature = "tmux"))]
            let _ = drag;
            self.schedule_save(cx);
            cx.notify();
        }
    }

    pub(crate) const fn config_flex_tabs(&self) -> bool {
        self.config.appearance.flex_tabs
    }

    pub(crate) const fn settings_open(&self) -> bool {
        self.settings.is_some()
    }

    /// Asks the platform for the configured frame: Native uses the desktop's decorations, Thin
    /// and Full draw Tabby's. Compositors without server decorations keep the drawn frame.
    /// Tells the platform whether the window is see-through: transparent below full opacity,
    /// blurred with "Acrylic background" where the compositor supports it.
    fn apply_background(&mut self, window: &Window) {
        let wanted = if self.config.appearance.blur {
            gpui::WindowBackgroundAppearance::Blurred
        } else if self.theme.alpha < 255 {
            gpui::WindowBackgroundAppearance::Transparent
        } else {
            gpui::WindowBackgroundAppearance::Opaque
        };
        if self.background_applied != Some(wanted) {
            self.background_applied = Some(wanted);
            window.set_background_appearance(wanted);
        }
    }

    fn apply_frame(&mut self, window: &Window, cx: &mut Context<Self>) {
        // The window opens with client decorations (Thin and Full). Asking again without a
        // compositor would fall back to server ones, so only a change to or from Native asks.
        let native = self.config.appearance.frame == dt_config::WindowFrame::Native;
        if self.frame_applied.unwrap_or(false) == native {
            self.frame_applied = Some(native);
            return;
        }
        self.frame_applied = Some(native);
        // GPUI's X11 window borrows its callbacks while an event is dispatched: ask from a task
        // that runs on the event loop, outside any callback.
        let decorations = if native {
            gpui::WindowDecorations::Server
        } else {
            gpui::WindowDecorations::Client
        };
        cx.spawn_in(window, async move |_, cx| {
            let _ = cx.update(|window, _| window.request_decorations(decorations));
        })
        .detach();
    }

    /// The icon of the profile a tab runs, as Tabby's `tab.icon`.
    pub(crate) fn tab_icon(&self, tab: &Tab, cx: &gpui::App) -> Option<&'static str> {
        let pane = tab.tree.focused().and_then(|id| tab.tree.get(id))?;
        let profile = pane.pane.read(cx).profile_id().map(str::to_owned);
        let icon = profile
            .and_then(|id| self.config.profiles.iter().find(|p| p.id == id))
            .and_then(|p| p.icon.clone());
        Some(crate::icons::for_font_awesome(icon.as_deref()))
    }

    pub(crate) const fn hide_tab_index(&self) -> bool {
        self.config.terminal.hide_tab_index
    }

    /// Tabby's "SFTP" button on SSH tabs, shown while the pointer is over the pane.
    #[cfg(feature = "sftp")]
    fn render_sftp_button(&self, id: PaneId, top: f32, cx: &mut Context<Self>) -> gpui::AnyElement {
        let theme = self.theme;
        div()
            .id(("sftp-open", id))
            .absolute()
            .top(px(top + 6.0))
            .right(px(16.0))
            .flex()
            .items_center()
            .gap_1()
            .px_2()
            .py(px(2.0))
            .rounded(px(4.0))
            .bg(crate::chrome::surface(theme.chrome, &theme))
            .text_color(rgb(theme.foreground))
            .text_size(px(12.0))
            .cursor_pointer()
            .opacity(0.0)
            .group_hover("pane", |style| style.opacity(1.0))
            .child(
                gpui::svg()
                    .path(crate::icons::FOLDER)
                    .size(px(12.0))
                    .text_color(rgb(theme.foreground)),
            )
            .child("SFTP")
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(cx.listener(move |this, _, window, cx| {
                if let Some(tab) = this.tabs.active_mut() {
                    tab.tree.focus(id);
                }
                this.open_sftp(window, cx);
            }))
            .into_any_element()
    }

    fn render_content(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let content = self.content.clone();
        let mut root = div().relative().flex_1().min_w_0().min_h_0().child(
            canvas(move |bounds, _, _| content.set(bounds), |_, (), _, _| ())
                .absolute()
                .size_full(),
        );
        let Some(tab) = self.tabs.active() else {
            // Tabby's start page while no tab is open.
            return root.child(self.render_start_page(cx));
        };
        let layout = tab.tree.visible_layout();
        let rules = crate::pane_bar::shown(self.config.terminal.pane_header, tab.tree.len())
            .then(|| self.title_rules());
        for (id, rect) in &layout {
            if let Some(slot) = tab.tree.get(*id) {
                let bar = rules
                    .as_ref()
                    .and_then(|rules| self.pane_bar_of(tab, *id, rules, cx));
                let top = if bar.is_some() {
                    crate::pane_bar::BAR_HEIGHT
                } else {
                    0.0
                };
                #[cfg(feature = "sftp")]
                let sftp_button = (slot.pane.read(cx).ssh_link.is_some()
                    && self.module_enabled("sftp"))
                .then(|| self.render_sftp_button(*id, top, cx));
                #[cfg(not(feature = "sftp"))]
                let sftp_button: Option<gpui::AnyElement> = None;
                root = root.child(
                    div()
                        .group("pane")
                        .absolute()
                        .left(relative(rect.x))
                        .top(relative(rect.y))
                        .w(relative(rect.w))
                        .h(relative(rect.h))
                        .overflow_hidden()
                        // The bar lies over the top padding, so the terminal keeps the same
                        // box as without it, only shorter.
                        .pt(px(top))
                        .child(slot.pane.clone())
                        .children(sftp_button)
                        .children(bar)
                        .children(crate::layout_probe::probe("pane", 0.0)),
                );
            }
        }
        if tab.tree.maximized().is_some() {
            return root;
        }
        let drop_zone = self.render_drop_zone();
        let border = rgb(self.theme.panel);
        for (id, rect) in layout {
            if tab.tree.resize_extent(id, Direction::Right).is_some() {
                root = root.child(
                    div()
                        .absolute()
                        .left(relative(rect.x + rect.w))
                        .ml(px(-DIVIDER_WIDTH / 2.0))
                        .top(relative(rect.y))
                        .h(relative(rect.h))
                        .w(px(DIVIDER_WIDTH))
                        .flex()
                        .justify_center()
                        .cursor_col_resize()
                        .child(div().w(px(1.0)).h_full().bg(border))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event, _, cx| {
                                this.on_divider_down(id, Direction::Right, event, cx);
                            }),
                        ),
                );
            }
            if tab.tree.resize_extent(id, Direction::Down).is_some() {
                root = root.child(
                    div()
                        .absolute()
                        .top(relative(rect.y + rect.h))
                        .mt(px(-DIVIDER_WIDTH / 2.0))
                        .left(relative(rect.x))
                        .w(relative(rect.w))
                        .h(px(DIVIDER_WIDTH))
                        .flex()
                        .items_center()
                        .cursor_row_resize()
                        .child(div().h(px(1.0)).w_full().bg(border))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, event, _, cx| {
                                this.on_divider_down(id, Direction::Down, event, cx);
                            }),
                        ),
                );
            }
        }
        root.children(drop_zone)
    }
}

impl Render for Workspace {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        crate::layout_probe::frame_start();
        self.apply_frame(window, cx);
        self.apply_background(window);
        #[cfg(feature = "mcp-server")]
        self.sync_mcp(window, cx);
        #[cfg(feature = "updater")]
        self.sync_updater(window, cx);
        self.sync_quake(window, cx);
        #[cfg(feature = "stats")]
        self.sync_stats(window, cx);
        let location = self.config.appearance.tabs_location;
        // Tabby hides the tab bar in fullscreen unless "Show tabs in fullscreen mode" is on.
        let show_bar = !window.is_fullscreen() || self.config.appearance.tabs_in_fullscreen;
        let bar = show_bar.then(|| self.render_tab_bar(location, window, cx));
        let full_frame = self.config.appearance.frame == dt_config::WindowFrame::Full;
        let settings = self
            .settings
            .as_ref()
            .filter(|_| self.settings_selected)
            .map(|(settings, _)| settings.clone());
        let content = if let Some(settings) = settings {
            div()
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .child(settings)
                .into_any_element()
        } else {
            {
                #[cfg(feature = "sftp")]
                let panel = self.sftp.as_ref().and_then(|open| {
                    let active = self.active_pane()?;
                    (open.pane == active.downgrade()).then(|| open.panel.clone())
                });
                #[cfg(not(feature = "sftp"))]
                let panel: Option<gpui::AnyElement> = None;
                #[cfg(feature = "ai")]
                let chat = self.ai.as_ref().map(|session| session.chat.clone());
                #[cfg(not(feature = "ai"))]
                let chat: Option<gpui::AnyElement> = None;
                div()
                    .relative()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .child(self.render_content(cx))
                    .children(panel)
                    .children(chat)
                    .into_any_element()
            }
        };
        #[cfg(feature = "stats")]
        let content = self.wrap_with_stats(content);
        let overlay = self.overlay.as_ref().map(|(palette, _)| palette.clone());
        let dialog = self.dialog.as_ref().map(|(dialog, _)| dialog.clone());
        let selector = self.selector_view();
        let root = div()
            .relative()
            .size_full()
            .flex()
            .bg(crate::chrome::surface(self.theme.background, &self.theme))
            .capture_key_down(cx.listener(Self::on_key))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up));
        // Side tabs need a title bar for the window controls, as Tabby's thin frame; the full
        // frame always has one.
        let vertical = matches!(location, TabsLocation::Left | TabsLocation::Right);
        let title = (crate::chrome::client_drawn(window)
            && (vertical || full_frame || bar.is_none()))
        .then(|| crate::chrome::title_bar(window, self.theme));
        let root = root.flex_col().children(title);
        let root = match location {
            TabsLocation::Top => root.children(bar).child(content),
            TabsLocation::Bottom => root.child(content).children(bar),
            TabsLocation::Left => root.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .children(bar)
                    .child(content),
            ),
            TabsLocation::Right => root.child(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_h_0()
                    .child(content)
                    .children(bar),
            ),
        };
        let welcome = self.welcome.then(|| self.render_welcome(cx));
        root.children(welcome)
            .children(dialog)
            .children(self.render_color_picker())
            .children(overlay)
            .children(selector)
            .children(self.render_tab_menu(cx))
            .children(self.pane_drag_listener(cx))
            .children(crate::chrome::resize_handles(window))
    }
}

#[cfg(test)]
mod tests {
    use super::{NoTerminalTab, when_no_terminal_tab};

    #[test]
    fn settings_keeps_the_window_after_the_last_terminal_tab() {
        assert_eq!(
            when_no_terminal_tab(true, true),
            NoTerminalTab::ShowSettings
        );
        assert_eq!(
            when_no_terminal_tab(true, false),
            NoTerminalTab::ShowSettings
        );
    }

    #[test]
    fn the_last_tab_of_any_kind_closes_the_window() {
        assert_eq!(
            when_no_terminal_tab(false, true),
            NoTerminalTab::CloseWindow
        );
        assert_eq!(when_no_terminal_tab(false, false), NoTerminalTab::OpenTab);
    }
}
