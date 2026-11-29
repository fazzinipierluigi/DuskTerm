//! One terminal pane: a PTY, its terminal state and its view.

use crate::backend::BackendSlot;
use crate::bridge::TerminalBridge;
use crate::connection_bar::{self, BarButton, BarClick, ConnState, Connection};
use crate::keys::{chord_input, mods, to_key_input};
#[cfg(feature = "save-output")]
use crate::pane_log::SharedLog;
use crate::resize_settle::{ResizeSettle, SETTLE_DELAY, Step};
use dt_config::{Bell, CursorStyle, LinkModifier, RightClick, TerminalSettings};
use dt_core::activity::{ActivityTracker, Notification};
use dt_core::hotkeys::Chord;
use dt_core::i18n::{tr, tr_with};
use dt_core::input::{InputModes, Key, KeyInput, Mods, encode_key};
use dt_core::mouse::{
    MouseAction, MouseButton as TermButton, MouseInput, MouseLevel, MouseModes, encode_mouse,
};
use dt_core::paste::{prepare_paste, transform_paste};
use dt_core::theme::Theme;
use dt_pty::{
    CommandSpec, PtySession, PtySink, SpawnConfig, TerminalBackend, detect_default_shell,
    inject_integration,
};
use dt_render::{FONT_FAMILY, Geometry, GridShaper, SharedTerminal, TerminalElement};
use dt_term::{MouseMode, Selection, SelectionKind, TermEvent, Terminal, TerminalConfig};
use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{
    AppContext as _, ClipboardItem, Context, DispatchPhase, ElementInputHandler, EventEmitter,
    FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, Modifiers, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement, PromptLevel, Render,
    ScrollWheelEvent, Styled, Task, Window, canvas, div, font, px, rgb,
};
use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

const INITIAL_COLS: u16 = 120;
const INITIAL_ROWS: u16 = 36;
const BLINK_INTERVAL: Duration = Duration::from_millis(530);
const NOTIFY_MIN_COMMAND: Duration = Duration::from_secs(10);
/// Tabby hides the unpinned toolbar one second after the pointer leaves it.
const BAR_HIDE_DELAY: Duration = Duration::from_secs(1);
const WAKE_WATCHDOG: Duration = Duration::from_millis(250);

/// Settings that a pane applies live.
#[allow(clippy::struct_excessive_bools, reason = "independent user settings")]
#[derive(Clone, Copy, Debug)]
pub struct PaneSettings {
    pub theme: Theme,
    pub font_size: f32,
    pub line_padding: f32,
    /// Space between the grid and the pane edges, in pixels.
    pub padding: f32,
    pub ligatures: bool,
    pub scrollback: usize,
    pub copy_on_select: bool,
    pub right_click: RightClick,
    pub paste_on_middle_click: bool,
    pub warn_on_multiline_paste: bool,
    pub scroll_on_input: bool,
    pub shell_integration: bool,
    pub cursor: CursorStyle,
    pub cursor_blink: bool,
    pub minimum_contrast: f32,
    pub font_weight: u16,
    pub font_weight_bold: u16,
    pub focus_follows_mouse: bool,
    pub bracketed_paste: bool,
    pub replace_line_breaks_on_paste: bool,
    pub trim_whitespace_on_paste: bool,
    pub bell: Bell,
    /// The linkifier module is on: text that looks like a link opens on click.
    pub links: bool,
    /// Whether new panes divert ZMODEM transfers (the module is on).
    pub zmodem: bool,
    /// Whether the connection bar offers SFTP (the module is on).
    pub sftp: bool,
    pub link_modifier: LinkModifier,
    /// The harness module is on: the pane's id is exported to its process as `DUSKTERM_PANE`.
    pub export_pane_id: bool,
}

impl PaneSettings {
    /// The cursor shape the terminal shows until an application picks one.
    const fn cursor_shape(&self) -> dt_term::CursorShape {
        match self.cursor {
            CursorStyle::Block => dt_term::CursorShape::Block,
            CursorStyle::Beam => dt_term::CursorShape::Bar,
            CursorStyle::Underline => dt_term::CursorShape::Underline,
        }
    }

    /// Reads pane settings from the configuration.
    #[must_use]
    pub const fn from_config(config: &TerminalSettings, theme: Theme, font_size: f32) -> Self {
        Self {
            theme,
            font_size,
            line_padding: config.line_padding,
            padding: config.padding,
            ligatures: config.ligatures,
            scrollback: config.scrollback,
            copy_on_select: config.copy_on_select,
            right_click: config.right_click,
            paste_on_middle_click: config.paste_on_middle_click,
            warn_on_multiline_paste: config.warn_on_multiline_paste,
            scroll_on_input: config.scroll_on_input,
            shell_integration: config.shell_integration,
            cursor: config.cursor,
            cursor_blink: config.cursor_blink,
            minimum_contrast: config.minimum_contrast_ratio,
            font_weight: config.font_weight,
            font_weight_bold: config.font_weight_bold,
            focus_follows_mouse: config.focus_follows_mouse,
            bracketed_paste: config.bracketed_paste,
            replace_line_breaks_on_paste: config.replace_line_breaks_on_paste,
            trim_whitespace_on_paste: config.trim_whitespace_on_paste,
            bell: config.bell,
            links: false,
            zmodem: true,
            sftp: true,
            link_modifier: config.link_modifier,
            export_pane_id: false,
        }
    }
}

/// Whether a new pane wraps its output in the ZMODEM tee.
#[cfg_attr(not(feature = "zmodem"), allow(dead_code))]
pub(crate) const fn wraps_zmodem(settings: &PaneSettings) -> bool {
    cfg!(feature = "zmodem") && settings.zmodem
}

impl Default for PaneSettings {
    fn default() -> Self {
        let config = TerminalSettings::default();
        Self::from_config(&config, Theme::dusk(), config.font_size)
    }
}

/// The URL to open for a link the linkifier finds at `col`: web addresses as they are, IP
/// addresses over `http://`, and file paths that exist (relative to `cwd` when not absolute).
fn text_link(line: &str, col: usize, cwd: Option<&str>) -> Option<String> {
    #[cfg(feature = "linkifier")]
    {
        use dt_mod_linkifier::Target;
        match dt_mod_linkifier::link_at(line, col)?.target {
            Target::Url(url) => Some(url),
            Target::Ip(ip) => Some(format!("http://{ip}")),
            Target::File(path) => {
                let expanded = match path.strip_prefix('~') {
                    Some(rest) => std::env::var("HOME").ok()? + rest,
                    None => path,
                };
                let mut full = std::path::PathBuf::from(&expanded);
                if full.is_relative() {
                    full = std::path::Path::new(cwd?).join(full);
                }
                full.exists().then(|| format!("file://{}", full.display()))
            }
        }
    }
    #[cfg(not(feature = "linkifier"))]
    {
        let _ = (line, col, cwd);
        None
    }
}

/// Tabby's line editing actions: the bytes its `baseTerminalTab` sends for each.
fn editing_bytes(id: &str) -> Option<&'static [u8]> {
    let windows = cfg!(windows);
    Some(match id {
        "previous-word" if windows => b"\x1b[1;5D",
        "previous-word" => b"\x1bb",
        "next-word" if windows => b"\x1b[1;5C",
        "next-word" => b"\x1bf",
        "delete-line" => b"\x1bw",
        "delete-previous-word" => b"\x17",
        "delete-next-word" if windows => b"\x1bd\x1b[3;5~",
        "delete-next-word" => b"\x1bd",
        "insert-new-line" => b"\x1b\r",
        _ => return None,
    })
}

/// Returns true once the pane that asked for a connection is gone.
pub type CancelCheck = Arc<dyn Fn() -> bool + Send + Sync>;

/// Opens a remote stream on a background thread. Returns a message the user can read on failure.
pub type Connector = Arc<
    dyn Fn(u16, u16, Arc<dyn PtySink>, CancelCheck) -> Result<Arc<dyn TerminalBackend>, String>
        + Send
        + Sync,
>;

/// How to start a pane.
#[derive(Clone, Default)]
#[allow(clippy::struct_excessive_bools, reason = "independent pane options")]
pub struct PaneOptions {
    /// Command to run. `None` starts the default shell with integration.
    pub command: Option<CommandSpec>,
    /// Working directory. A directory that no longer exists is ignored.
    pub cwd: Option<PathBuf>,
    pub env: Vec<(String, String)>,
    pub profile_id: Option<String>,
    /// Installs shell integration into `command`, which must then be a shell.
    pub integrate: bool,
    pub settings: PaneSettings,
    /// Opens a remote stream instead of a local command.
    pub connector: Option<Connector>,
    /// Starts with this message and no process, until [`TerminalPane::connect`] is called.
    pub waiting: Option<String>,
    /// A closed session offers to reconnect on any key, as Tabby's SSH tabs.
    pub reconnectable: bool,
    /// Title until the program sets one: a connection's profile name, as Tabby.
    pub title: Option<String>,
    /// The program cannot change the title, as Tabby's "Disable dynamic tab title".
    pub fixed_title: bool,
    /// Clears the screen once connected, as Tabby's "Clear terminal after connection".
    pub clear_on_connect: bool,
    /// A serial pane's line editor, kept across reconnects.
    #[cfg(feature = "serial")]
    pub serial_editor: Option<dt_mod_serial::SharedEditor>,
    /// A connection pane's toolbar, as Tabby's: `None` for local shells.
    pub connection: Option<Connection>,
    /// An SSH pane runs this command instead of the login shell, such as `tmux attach -t x`.
    /// Runtime only: the session file keeps the profile, so a restored tab opens the plain
    /// profile. A reconnect runs it again.
    #[cfg(feature = "ssh")]
    pub remote_command: Option<String>,
    /// This pane runs `tmux -CC`: its stream is read as tmux control mode once it starts.
    #[cfg(feature = "tmux")]
    pub(crate) tmux_gateway: Option<Arc<crate::tmux_control::Gateway>>,
    /// This pane shows the tmux pane with this id, through the control client.
    #[cfg(feature = "tmux")]
    pub(crate) tmux_pane: Option<(Arc<crate::tmux_control::Gateway>, u32)>,
}

/// What a pane reports to its container.
#[derive(Clone, Debug, Eq, PartialEq)]
pub enum PaneEvent {
    TitleChanged(String),
    CwdChanged,
    Focused,
    Exited,
    CloseRequested,
    /// The user pressed a key in a closed reconnectable session.
    ReconnectRequested,
    /// The wait before an automatic reconnect is over.
    #[cfg(feature = "serial")]
    RetryDue,
    /// A button of the connection toolbar was clicked.
    Bar(BarButton),
    /// The toolbar's Pin was clicked: the window's toolbars change together.
    PinToggled,
    /// A command finished, with its output; sent only while a plugin may read output.
    CommandFinished(String),
    /// The program asked for a notification (OSC 9 or OSC 777); the pane shows it.
    Notified {
        title: String,
        body: String,
    },
    /// The output log hit a disk error and stopped.
    #[cfg(feature = "save-output")]
    LogFailed {
        path: PathBuf,
        error: String,
    },
    /// A sudo prompt appeared. The workspace looks up the saved password.
    #[cfg(feature = "auto-sudo")]
    SudoPrompt {
        target: dt_mod_ssh::SshTarget,
        generation: u64,
    },
}

impl EventEmitter<PaneEvent> for TerminalPane {}

/// An open output log of a pane.
#[cfg(feature = "save-output")]
struct OpenLog {
    log: Arc<SharedLog>,
    _timer: Task<()>,
}

/// A terminal with its own PTY.
#[allow(clippy::struct_excessive_bools, reason = "independent pane state")]
pub struct TerminalPane {
    pub(crate) terminal: SharedTerminal,
    pub(crate) geometry: Rc<Cell<Option<Geometry>>>,
    pub(crate) preedit: Option<String>,
    bridge: Arc<TerminalBridge>,
    /// Where sessions write their output: the bridge, through the ZMODEM tee when built in.
    sink: Arc<dyn PtySink>,
    /// The ZMODEM tee, when the module was on as the pane started.
    #[cfg(feature = "zmodem")]
    zmodem: Option<Arc<crate::zmodem::Shared>>,
    backend: Arc<BackendSlot>,
    start_error: Option<String>,
    theme: Theme,
    focus: FocusHandle,
    on_grid: Rc<dyn Fn(u16, u16)>,
    on_painted: Rc<dyn Fn()>,
    selection_stale: Rc<Cell<bool>>,
    selection: Option<Selection>,
    selecting: bool,
    pressed: Option<TermButton>,
    scroll_remainder: f32,
    activity: ActivityTracker,
    exit: Option<Option<i32>>,
    cursor_on: bool,
    blink_task: Option<Task<()>>,
    /// Whether the pane had the focus when the blink was last decided.
    blink_focused: bool,
    /// Settings changed: the next render restarts or stops the blink timer.
    blink_stale: bool,
    /// Tabby's visual bell: the pane flashes briefly.
    bell_flash: bool,
    /// A notice the program or a harness asked for, shown for a few seconds.
    notice: Option<(String, String)>,
    notice_task: Option<Task<()>>,
    /// The local process started for this pane, for its CPU and memory figures.
    #[cfg_attr(not(feature = "stats"), allow(dead_code))]
    child_pid: Option<u32>,
    /// The highlight module's rules, when it is on.
    highlighter: Option<dt_render::Highlighter>,
    /// The background module's image and its opacity.
    background: Option<(std::path::PathBuf, f32)>,
    /// A plugin reads finished commands' output; otherwise nothing is copied.
    report_output: bool,
    wake_watchdog: Option<Task<()>>,
    /// The window the pane is shown in: a pane dragged to another window follows it there.
    shown_in: Rc<Cell<gpui::AnyWindowHandle>>,
    /// Follows the activation of `shown_in`.
    activation_watch: Option<gpui::Subscription>,
    shaper: Rc<RefCell<GridShaper>>,
    title: String,
    cwd: Option<String>,
    profile_id: Option<String>,
    settings: PaneSettings,
    reconnectable: bool,
    fixed_title: bool,
    clear_on_connect: bool,
    #[cfg(feature = "auto-sudo")]
    sudo: Option<crate::sudo::PaneSudo>,
    /// The SSH session behind this pane, for the SFTP panel.
    #[cfg(feature = "ssh")]
    pub(crate) ssh_link: Option<crate::ssh::SshLink>,
    /// [`PaneOptions::remote_command`], kept for reconnects.
    #[cfg(feature = "ssh")]
    remote_command: Option<String>,
    #[cfg(feature = "serial")]
    serial: SerialState,
    /// The connection toolbar, its window-wide pin, and whether hovering revealed it.
    connection: Option<Connection>,
    pin_toolbar: Rc<Cell<bool>>,
    bar_revealed: bool,
    bar_hide: Option<Task<()>>,
    /// The backend count when the last connection started, so an attach means "open".
    connect_attaches: u64,
    /// The open output log, and its flush timer (dropped with it, so it runs only while logging).
    #[cfg(feature = "save-output")]
    log: Option<OpenLog>,
    /// Closed by hand: the session end setting does not apply, as Tabby's `isDisconnectedByHand`.
    by_hand: bool,
    /// Whether the current connection may still write into the pane.
    live: Arc<AtomicBool>,
    /// The tmux control client this pane carries, or the tmux pane it shows.
    #[cfg(feature = "tmux")]
    tmux: Option<TmuxRole>,
}

/// A pane's part in tmux control mode.
#[cfg(feature = "tmux")]
enum TmuxRole {
    Gateway(Arc<crate::tmux_control::Gateway>),
    Pane(Arc<crate::tmux_control::Gateway>, u32),
}

/// Stops the current connection's way into the pane and opens one for the next connection.
fn next_connection(live: &mut Arc<AtomicBool>) {
    live.store(false, Ordering::Release);
    *live = Arc::new(AtomicBool::new(true));
}

/// One connection's way into the pane. Once the app stops that connection (disconnect or
/// reconnect), its late output and end no longer reach the pane, which may already show the
/// next connection.
struct ConnectionSink {
    inner: Arc<dyn PtySink>,
    live: Arc<AtomicBool>,
}

impl PtySink for ConnectionSink {
    fn output(&self, bytes: &[u8]) {
        if self.live.load(Ordering::Acquire) {
            self.inner.output(bytes);
        }
    }

    fn exited(&self, code: Option<i32>) {
        if self.live.load(Ordering::Acquire) {
            self.inner.exited(code);
        }
    }
}

/// A serial pane's line editor and automatic reconnect. The retry is a GPUI timer, dropped
/// with the pane.
#[cfg(feature = "serial")]
#[derive(Default)]
struct SerialState {
    editor: Option<dt_mod_serial::SharedEditor>,
    backoff: dt_mod_serial::Backoff,
    timer: Option<Task<()>>,
    /// The backend slot's attach count when the last connection started.
    attaches: u64,
    /// Closed by hand: no automatic reconnect until the next connect.
    suspended: bool,
}

#[cfg(feature = "serial")]
impl SerialState {
    /// A connection starts: automatic reconnects are allowed again.
    fn begin_connect(&mut self, attaches: u64) {
        self.timer = None;
        self.suspended = false;
        self.attaches = attaches;
    }

    /// The wait before the next automatic attempt, or `None` after a disconnect by hand. A
    /// session that had opened (`attaches` moved) starts again from the shortest wait.
    fn next_wait(&mut self, attaches: u64) -> Option<Duration> {
        if self.suspended {
            return None;
        }
        if attaches != self.attaches {
            self.backoff.reset();
        }
        self.attaches = attaches;
        Some(self.backoff.next_delay())
    }

    fn reset(&mut self) {
        self.timer = None;
        self.backoff.reset();
    }

    fn suspend(&mut self) {
        self.reset();
        self.suspended = true;
    }
}

fn integration_dir() -> PathBuf {
    let base = std::env::var_os("XDG_CACHE_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|home| PathBuf::from(home).join(".cache")))
        .unwrap_or_else(std::env::temp_dir);
    base.join("duskterm").join("shell")
}

fn shell_command(command: Option<CommandSpec>, integrate: bool, enabled: bool) -> CommandSpec {
    let is_shell = command.is_none() || integrate;
    let shell = command.unwrap_or_else(detect_default_shell);
    if !is_shell || !enabled {
        return shell;
    }
    if std::env::var_os("DUSKTERM_NO_SHELL_INTEGRATION").is_some() {
        return shell;
    }
    match inject_integration(shell.clone(), &integration_dir()) {
        Ok(spec) => spec,
        Err(error) => {
            tracing::warn!(%error, "starting without shell integration");
            shell
        }
    }
}

/// Starts a local shell later, once its environment is ready.
#[must_use]
pub fn local_connector(options: &PaneOptions) -> Connector {
    let (command, integrate, enabled) = (
        options.command.clone(),
        options.integrate,
        options.settings.shell_integration,
    );
    let cwd = options.cwd.clone().filter(|dir| dir.is_dir());
    let env = options.env.clone();
    Arc::new(move |cols, rows, sink: Arc<dyn PtySink>, _| {
        let spawn = SpawnConfig {
            cols,
            rows,
            command: Some(shell_command(command.clone(), integrate, enabled)),
            cwd: cwd.clone(),
            env: env.clone(),
        };
        PtySession::spawn(spawn, sink)
            .map(|session| Arc::new(session) as Arc<dyn TerminalBackend>)
            .map_err(|error| error.to_string())
    })
}

/// Startup phases of the first pane paint (benchmark builds). GPUI draws a new window once
/// inside `open_window` and presents that frame at the next frame request, so the request
/// after it has the first frame on screen: `first_frame` is an upper bound, at most one vsync
/// late.
fn time_first_frame(window: &mut Window) {
    if crate::probe::painted() {
        window.on_next_frame(|window, _| {
            crate::probe::mark("frame_requested");
            window.on_next_frame(|_, _| crate::probe::mark("first_frame"));
        });
    }
}

/// What [`start_local`] returns: the process id, or the error to show.
type Started = Result<Option<u32>, String>;

/// Starts a local shell. On Windows it starts on a background thread, so the window's first
/// frame never waits for the PTY and the process to be created (`CreatePseudoConsole` starts a
/// console host before `CreateProcessW` starts the shell); input and the grid size wait in the
/// backend slot until the session attaches, and a pane closed or disconnected meanwhile drops
/// the session, which ends the process. Returns `None` then: the pane learns the result later.
/// Elsewhere a spawn takes about a millisecond and the shell's first output then reaches the
/// first frame, while in the background it missed it by one vsync (headless mutter, 2026-11-28),
/// so it stays on this thread and the result is returned.
fn spawn_local(
    spawn: SpawnConfig,
    sink: Arc<dyn PtySink>,
    backend: &Arc<BackendSlot>,
    live: &Arc<AtomicBool>,
    cx: &mut Context<TerminalPane>,
) -> Option<Started> {
    let slot = Arc::downgrade(backend);
    if !cfg!(windows) {
        return Some(start_local(spawn, sink, &slot, live));
    }
    let live = live.clone();
    // Runs at once on the background executor, even before the app's event loop starts.
    let started = cx
        .background_executor()
        .spawn(async move { start_local(spawn, sink, &slot, &live) });
    cx.spawn(async move |this, cx| {
        let started = started.await;
        let _ = this.update(cx, |view, cx| {
            match started {
                Ok(pid) => view.child_pid = pid,
                Err(error) => view.start_error = Some(error),
            }
            cx.notify();
        });
    })
    .detach();
    None
}

/// The blocking part of [`spawn_local`]: starts the session and attaches it to the slot, unless
/// the pane went away (the slot is gone) or was disconnected (`live` is false), in which case
/// the session is dropped and its process ends. Returns the process id, or the error to show.
fn start_local(
    spawn: SpawnConfig,
    sink: Arc<dyn PtySink>,
    slot: &std::sync::Weak<BackendSlot>,
    live: &AtomicBool,
) -> Started {
    crate::probe::mark("pty_spawn_started");
    let session = PtySession::spawn(spawn, sink).map_err(|error| error.to_string());
    crate::probe::mark("pty_spawned");
    session.map(|session| {
        let pid = session.process_id();
        if let Some(slot) = slot.upgrade() {
            slot.attach_if_live(Arc::new(session), live);
        }
        pid
    })
}

fn start_remote(
    connector: Connector,
    sink: &Arc<dyn PtySink>,
    backend: &Arc<BackendSlot>,
    clear_on_connect: bool,
    live: &Arc<AtomicBool>,
) {
    let sink: Arc<dyn PtySink> = Arc::new(ConnectionSink {
        inner: sink.clone(),
        live: live.clone(),
    });
    let sink = &sink;
    let slot = Arc::downgrade(backend);
    let watched = slot.clone();
    let alive = live.clone();
    // A pane closed, or a connection stopped by hand, cancels the attempt.
    let cancelled: CancelCheck =
        Arc::new(move || watched.strong_count() == 0 || !alive.load(Ordering::Acquire));
    let attach_live = live.clone();
    let spawned = std::thread::Builder::new()
        .name("dt-connect".into())
        .spawn({
            let bridge = sink.clone();
            move || match connector(INITIAL_COLS, INITIAL_ROWS, bridge.clone(), cancelled) {
                Ok(remote) => {
                    // Checked under the slot's lock, so a disconnect racing this attach never
                    // leaves an unseen session attached.
                    if let Some(backend) = slot.upgrade()
                        && backend.attach_if_live(remote, &attach_live)
                        && clear_on_connect
                    {
                        bridge.output(b"\x1b[H\x1b[2J");
                    }
                }
                Err(message) => {
                    let text = tr_with("Connection failed: {error}", &[("error", &message)]);
                    bridge.output(format!("\r\n{text}\r\n").as_bytes());
                    bridge.exited(None);
                }
            }
        });
    if let Err(error) = spawned {
        let text = tr_with(
            "Connection failed: {error}",
            &[("error", &error.to_string())],
        );
        sink.output(format!("{text}\r\n").as_bytes());
        sink.exited(None);
    }
}

/// Real-key flows read the pane's text through this file.
/// What decides whether a pane's cursor blinks.
#[derive(Clone, Copy, Debug)]
struct BlinkState {
    window_active: bool,
    /// The pane has the keyboard focus.
    focused: bool,
    /// The session runs and its cursor is visible with a blinking shape.
    cursor_blinks: bool,
}

/// Only the focused pane of the active window blinks, as in Tabby (xterm.js draws an unfocused
/// cursor hollow and steady): a window runs one blink timer however many panes it shows, and
/// none while it is in the background.
const fn blinks(state: BlinkState) -> bool {
    state.window_active && state.focused && state.cursor_blinks
}

fn dump_screen(terminal: &SharedTerminal) {
    static PATH: std::sync::OnceLock<Option<PathBuf>> = std::sync::OnceLock::new();
    let path =
        PATH.get_or_init(|| crate::test_hooks::var("DUSKTERM_TEST_SCREEN").map(PathBuf::from));
    if let Some(path) = path
        && let Ok(term) = terminal.lock()
    {
        let _ = std::fs::write(path, term.logical_lines().join("\n"));
    }
}

fn is_modifier_key(key: &str) -> bool {
    matches!(
        key,
        "shift" | "control" | "alt" | "platform" | "function" | "capslock"
    )
}

/// How long a notice stays in the pane's corner.
const NOTICE_TIME: Duration = Duration::from_secs(6);

/// The id the AI tools, the MCP server and `DUSKTERM_PANE` give a pane: its entity's slot,
/// unique among live entities and short to read.
pub(crate) fn pane_id(entity: gpui::EntityId) -> String {
    (entity.as_u64() & 0xffff_ffff).to_string()
}

/// Records a notice for the real-key flows; nothing without the hook.
fn dump_notice(title: &str, body: &str) {
    if let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_NOTICES") {
        use std::io::Write as _;
        if let Ok(mut file) = std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(path)
        {
            let _ = writeln!(file, "notice {title}|{body}");
        }
    }
}

fn notify_desktop(note: &Notification) {
    if !cfg!(target_os = "linux") {
        return;
    }
    let spawned = std::process::Command::new("notify-send")
        .args(["--app-name=DuskTerm", &note.title, &note.body])
        .spawn();
    if let Ok(mut child) = spawned {
        std::thread::spawn(move || {
            let _ = child.wait();
        });
    }
}

fn mouse_modes(terminal: &Terminal) -> MouseModes {
    let modes = terminal.modes();
    let level = match modes.mouse {
        MouseMode::Off => MouseLevel::Off,
        MouseMode::Press => MouseLevel::Press,
        MouseMode::Drag => MouseLevel::Drag,
        MouseMode::Any => MouseLevel::Any,
    };
    MouseModes {
        level,
        sgr: modes.mouse_sgr,
    }
}

const fn term_button(button: MouseButton) -> TermButton {
    match button {
        MouseButton::Left => TermButton::Left,
        MouseButton::Right => TermButton::Right,
        _ => TermButton::Middle,
    }
}

impl TerminalPane {
    #[allow(clippy::too_many_lines, reason = "linear wiring of one view")]
    pub fn new(options: PaneOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        crate::probe::mark("view_new");
        let settings = options.settings;
        let config = TerminalConfig {
            cols: INITIAL_COLS,
            rows: INITIAL_ROWS,
            scrollback: settings.scrollback,
        };
        let terminal: SharedTerminal = Arc::new(Mutex::new(Terminal::new(config)));
        let start_cwd = options.cwd.filter(|dir| dir.is_dir());
        let (wake_tx, mut wake_rx) = unbounded::<()>();
        let bridge = Arc::new(TerminalBridge::new(terminal.clone(), move || {
            let _ = wake_tx.unbounded_send(());
        }));
        let backend = Arc::new(BackendSlot::default());
        // Output reaches the terminal through the ZMODEM tee, which diverts transfers.
        // With the module off, no tee, no task and no channel for it.
        #[cfg(feature = "zmodem")]
        let (sink, zmodem): (Arc<dyn PtySink>, _) = if wraps_zmodem(&options.settings) {
            let (shared, sink, requests) =
                crate::zmodem::wrap(bridge.clone(), Arc::downgrade(&backend));
            crate::zmodem::watch(requests, shared.clone(), cx);
            (sink, Some(shared))
        } else {
            (bridge.clone(), None)
        };
        #[cfg(not(feature = "zmodem"))]
        let sink: Arc<dyn PtySink> = bridge.clone();
        #[cfg(feature = "tmux")]
        let tmux = match (options.tmux_gateway, options.tmux_pane) {
            (Some(gateway), _) => Some(TmuxRole::Gateway(gateway)),
            (None, Some((gateway, pane))) => Some(TmuxRole::Pane(gateway, pane)),
            (None, None) => None,
        };
        #[cfg(feature = "tmux")]
        let sink: Arc<dyn PtySink> = match &tmux {
            Some(TmuxRole::Gateway(gateway)) => {
                gateway.set_writer(Arc::downgrade(&backend));
                Arc::new(crate::tmux_control::GatewaySink {
                    inner: sink,
                    gateway: gateway.clone(),
                })
            }
            _ => sink,
        };
        let live = Arc::new(AtomicBool::new(true));
        let mut started = None;
        // A tmux pane has no process here: tmux draws it, the control client carries it.
        #[cfg(feature = "tmux")]
        let carried = if let Some(TmuxRole::Pane(gateway, pane)) = &tmux {
            backend.attach(gateway.attach_pane(*pane, sink.clone()));
            true
        } else {
            false
        };
        #[cfg(not(feature = "tmux"))]
        let carried = false;
        if carried {
            // Attached above.
        } else if let Some(connector) = options.connector {
            bridge.output(format!("{}...\r\n", tr("Connecting")).as_bytes());
            start_remote(connector, &sink, &backend, options.clear_on_connect, &live);
        } else if let Some(message) = &options.waiting {
            bridge.output(format!("{message}\r\n").as_bytes());
        } else {
            let mut env = options.env;
            if settings.export_pane_id {
                env.push(("DUSKTERM_PANE".to_owned(), pane_id(cx.entity_id())));
            }
            let spawn = SpawnConfig {
                cols: INITIAL_COLS,
                rows: INITIAL_ROWS,
                command: Some(shell_command(
                    options.command,
                    options.integrate,
                    settings.shell_integration,
                )),
                cwd: start_cwd.clone(),
                env,
            };
            started = spawn_local(spawn, sink.clone(), &backend, &live, cx);
        }
        let (child_pid, start_error) = match started {
            Some(Ok(pid)) => (pid, None),
            Some(Err(error)) => (None, Some(error)),
            None => (None, None),
        };
        let weak = Arc::downgrade(&backend);
        bridge.set_reply_writer(move |bytes| {
            if let Some(backend) = weak.upgrade() {
                backend.write(bytes);
            }
        });
        // Output wakes the pane in the window it is shown in now, which changes when the pane
        // is dragged to another window.
        let shown_in = Rc::new(Cell::new(window.window_handle()));
        let wake_window = shown_in.clone();
        cx.spawn(async move |this, cx| {
            while wake_rx.next().await.is_some() {
                let woke = cx.update_window(wake_window.get(), |_, window, cx| {
                    this.update(cx, |view, cx| view.on_wake(window, cx))
                });
                match woke {
                    Ok(Ok(())) => {}
                    // The pane is gone.
                    Ok(Err(_)) => break,
                    // Its window closed: the pane is gone with it, or on its way to another.
                    Err(_) => {
                        if this.upgrade().is_none() {
                            break;
                        }
                    }
                }
            }
        })
        .detach();
        let selection_stale = Rc::new(Cell::new(false));
        // The grid and the PTY follow the view's size once it settles (see `resize_settle`):
        // while a drag goes on the view cuts or pads rows, and a timer repaints the pane when
        // the settle delay is over so the last size applies without another event.
        let (settle_tx, mut settle_rx) = unbounded::<Duration>();
        cx.spawn_in(window, async move |this, cx| {
            while let Some(wait) = settle_rx.next().await {
                cx.background_executor().timer(wait).await;
                while settle_rx.try_recv().is_ok() {}
                if this.update(cx, |_, cx| cx.notify()).is_err() {
                    break;
                }
            }
        })
        .detach();
        let on_grid: Rc<dyn Fn(u16, u16)> = {
            let (terminal, backend, stale) =
                (terminal.clone(), backend.clone(), selection_stale.clone());
            let settle = RefCell::new(ResizeSettle::new(SETTLE_DELAY));
            Rc::new(move |cols, rows| {
                let Ok(mut term) = terminal.lock() else {
                    return;
                };
                let mut settle = settle.borrow_mut();
                match settle.observe((cols, rows), term.size(), Instant::now()) {
                    Step::Apply(cols, rows) => {
                        term.resize(cols, rows);
                        drop(term);
                        settle.resized(Instant::now());
                        stale.set(true);
                        backend.resize(cols, rows);
                    }
                    Step::Wait(wait) => {
                        let _ = settle_tx.unbounded_send(wait);
                    }
                    Step::Idle => {}
                }
            })
        };
        let on_painted: Rc<dyn Fn()> = {
            let bridge = bridge.clone();
            Rc::new(move || {
                crate::probe::mark("first_paint_start");
                crate::probe::paint_start();
                crate::telemetry::paint_start();
                bridge.begin_frame();
            })
        };
        let auto_input = crate::probe::auto_input_count();
        if auto_input > 0 {
            cx.spawn(async move |this, cx| {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                for _ in 0..auto_input {
                    if this
                        .update(cx, |view, cx| view.send_user_input(b"x".to_vec(), cx))
                        .is_err()
                    {
                        break;
                    }
                    cx.background_executor()
                        .timer(Duration::from_millis(33))
                        .await;
                }
            })
            .detach();
        }
        if let Ok(mut term) = terminal.lock() {
            term.set_default_cursor(settings.cursor_shape(), settings.cursor_blink);
        }
        let focus = cx.focus_handle();
        window.focus(&focus);
        let activation_watch = Some(Self::watch_activation(window, cx));
        Self {
            terminal,
            geometry: Rc::new(Cell::new(None)),
            preedit: None,
            bridge,
            sink,
            #[cfg(feature = "zmodem")]
            zmodem,
            backend,
            start_error,
            theme: settings.theme,
            focus,
            on_grid,
            on_painted,
            selection_stale,
            selection: None,
            selecting: false,
            pressed: None,
            scroll_remainder: 0.0,
            activity: ActivityTracker::new(NOTIFY_MIN_COMMAND),
            exit: None,
            cursor_on: true,
            blink_task: None,
            blink_focused: false,
            blink_stale: true,
            bell_flash: false,
            notice: None,
            notice_task: None,
            child_pid,
            highlighter: None,
            background: None,
            report_output: false,
            wake_watchdog: None,
            shown_in,
            activation_watch,
            shaper: Rc::new(RefCell::new(GridShaper::new())),
            title: options.title.unwrap_or_else(|| "DuskTerm".to_owned()),
            cwd: start_cwd.map(|dir| dir.display().to_string()),
            profile_id: options.profile_id,
            settings,
            reconnectable: options.reconnectable,
            fixed_title: options.fixed_title,
            clear_on_connect: options.clear_on_connect,
            #[cfg(feature = "auto-sudo")]
            sudo: None,
            #[cfg(feature = "ssh")]
            ssh_link: None,
            #[cfg(feature = "ssh")]
            remote_command: options.remote_command,
            #[cfg(feature = "serial")]
            serial: SerialState {
                editor: options.serial_editor,
                ..SerialState::default()
            },
            connection: options.connection,
            pin_toolbar: Rc::new(Cell::new(true)),
            bar_revealed: false,
            bar_hide: None,
            connect_attaches: 0,
            #[cfg(feature = "save-output")]
            log: None,
            by_hand: false,
            live,
            #[cfg(feature = "tmux")]
            tmux,
        }
    }

    /// Starts writing this pane's output to a new log file in `dir`; a log already open is
    /// closed first. Returns the file.
    #[cfg(feature = "save-output")]
    pub(crate) fn start_log(
        &mut self,
        dir: &std::path::Path,
        title: &str,
        cx: &mut Context<Self>,
    ) -> std::io::Result<PathBuf> {
        self.stop_log();
        let log = dt_mod_save_output::OutputLog::create(dir, title, std::time::SystemTime::now())?;
        let path = log.path().to_owned();
        let log = SharedLog::new(log);
        let tap = log.clone();
        self.bridge
            .set_tap(Some(move |bytes: &[u8]| tap.write(bytes)));
        // Buffered text reaches the file once a second, with no thread of its own. A disk
        // error found there stops the log and is reported.
        let flushed = log.clone();
        let timer = cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_secs(1)).await;
                let Ok(error) = this.update(cx, |_, _| flushed.check()) else {
                    break;
                };
                if let Some(error) = error {
                    let _ = this.update(cx, |pane, cx| pane.fail_log(&error, cx));
                    break;
                }
            }
        });
        self.log = Some(OpenLog { log, _timer: timer });
        Ok(path)
    }

    /// A disk error: closes the log and tells the workspace.
    #[cfg(feature = "save-output")]
    fn fail_log(&mut self, error: &str, cx: &mut Context<Self>) {
        self.bridge.set_tap(None::<fn(&[u8]) -> bool>);
        if let Some(open) = self.log.take() {
            cx.emit(PaneEvent::LogFailed {
                path: open.log.path(),
                error: error.to_owned(),
            });
        }
    }

    /// Closes the log, writing what is buffered. Returns its file and the error that cut it
    /// short, if any; `None` when no log was open.
    #[cfg(feature = "save-output")]
    pub(crate) fn stop_log(&mut self) -> Option<(PathBuf, Option<String>)> {
        self.bridge.set_tap(None::<fn(&[u8]) -> bool>);
        Some(self.log.take()?.log.finish())
    }

    /// Whether the output is being logged.
    #[cfg(feature = "save-output")]
    pub(crate) fn is_logging(&self) -> bool {
        self.log.is_some()
    }

    /// The focus handle of this pane.
    #[must_use]
    pub fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The latest title set by the program.
    #[must_use]
    pub fn title(&self) -> &str {
        &self.title
    }

    /// The working directory reported by the shell, or the starting one.
    #[must_use]
    pub fn cwd(&self) -> Option<&str> {
        self.cwd.as_deref()
    }

    /// Opens a new remote stream in this pane, keeping its scrollback, as Tabby reconnects.
    pub fn connect(&mut self, connector: Connector, cx: &mut Context<Self>) {
        #[cfg(feature = "serial")]
        {
            self.serial.begin_connect(self.backend.attaches());
        }
        next_connection(&mut self.live);
        self.by_hand = false;
        self.connect_attaches = self.backend.attaches();
        self.bridge.reset_exit();
        self.exit = None;
        if self.reconnectable {
            self.bridge
                .output(format!("{}...\r\n", tr("Connecting")).as_bytes());
        }
        start_remote(
            connector,
            &self.sink,
            &self.backend,
            self.clear_on_connect,
            &self.live,
        );
        cx.notify();
    }

    /// Closes the session by hand, as Tabby's `disconnect()`: no automatic reconnect follows
    /// (`isDisconnectedByHand`), a pending one is dropped and the serial backoff is reset, so
    /// the next automatic wait starts from the shortest one, and the pane shows the session closed at once, since a session
    /// the app stopped reports no end.
    pub(crate) fn disconnect(&mut self, cx: &mut Context<Self>) {
        #[cfg(feature = "serial")]
        self.stop_retry();
        self.by_hand = true;
        self.live.store(false, Ordering::Release);
        drop(self.backend.detach());
        if self.exit.is_none() {
            self.exit = Some(None);
            self.blink_task = None;
            self.cursor_on = true;
        }
        cx.notify();
    }

    /// The tmux control client this pane runs, if it is a gateway.
    #[cfg(feature = "tmux")]
    pub(crate) fn tmux_gateway(&self) -> Option<&Arc<crate::tmux_control::Gateway>> {
        match &self.tmux {
            Some(TmuxRole::Gateway(gateway)) => Some(gateway),
            _ => None,
        }
    }

    /// The tmux pane this pane shows, if it is a control pane.
    #[cfg(feature = "tmux")]
    pub(crate) fn tmux_pane(&self) -> Option<u32> {
        match &self.tmux {
            Some(TmuxRole::Pane(_, pane)) => Some(*pane),
            _ => None,
        }
    }

    /// The grid that `area` would hold with this pane's font and padding, once the pane was
    /// laid out.
    #[cfg(feature = "tmux")]
    pub(crate) fn grid_for(&self, area: gpui::Bounds<gpui::Pixels>) -> Option<(u16, u16)> {
        let geometry = self.geometry.get()?;
        let full = Geometry::new(area, geometry.metrics, geometry.padding);
        Some((full.cols, full.rows))
    }

    /// A cell's width and height and the padding on each side, once the pane was laid out.
    #[cfg(feature = "tmux")]
    pub(crate) fn cell_box(&self) -> Option<((f32, f32), f32)> {
        let geometry = self.geometry.get()?;
        Some((
            (geometry.metrics.width, geometry.metrics.height),
            geometry.padding,
        ))
    }

    /// The terminal's size in cells.
    #[cfg(feature = "tmux")]
    pub(crate) fn cell_size(&self) -> Option<(u16, u16)> {
        self.terminal.lock().ok().map(|term| term.size())
    }

    /// Whether the session was closed by hand since the last connect.
    pub(crate) const fn closed_by_hand(&self) -> bool {
        self.by_hand
    }

    /// The connection toolbar's kind and target, `None` for a local shell.
    pub(crate) const fn connection(&self) -> Option<&Connection> {
        self.connection.as_ref()
    }

    /// Where the session is, as the toolbar's status dot shows it.
    pub(crate) fn conn_state(&self) -> ConnState {
        ConnState::of(self.exit, self.backend.attaches(), self.connect_attaches)
    }

    /// Shares the window's toolbar pin, as Tabby's `pinTerminalToolbar`.
    pub(crate) fn set_toolbar_pin(&mut self, pin: Rc<Cell<bool>>) {
        self.pin_toolbar = pin;
    }

    fn on_bar_click(&mut self, click: BarClick, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        cx.emit(PaneEvent::Focused);
        match click {
            BarClick::Button(button) => cx.emit(PaneEvent::Bar(button)),
            BarClick::Pin => {
                self.bar_revealed = false;
                cx.emit(PaneEvent::PinToggled);
            }
        }
        cx.notify();
    }

    /// Tabby reveals the unpinned toolbar while the pointer is at the top of the pane and
    /// hides it a second after the pointer leaves it.
    fn reveal_bar(&mut self, event: &MouseMoveEvent, cx: &mut Context<Self>) {
        if self.connection.is_none() || self.pin_toolbar.get() {
            return;
        }
        let Some(geometry) = self.geometry.get() else {
            return;
        };
        // Measured from the pane's top edge, not the padded grid.
        let over = f32::from(event.position.y - geometry.pane_top()) < connection_bar::BAR_HEIGHT;
        if over {
            self.bar_hide = None;
            if !self.bar_revealed {
                self.bar_revealed = true;
                cx.notify();
            }
        } else if self.bar_revealed && self.bar_hide.is_none() {
            self.bar_hide = Some(cx.spawn(async move |this, cx| {
                cx.background_executor().timer(BAR_HIDE_DELAY).await;
                let _ = this.update(cx, |this, cx| {
                    this.bar_hide = None;
                    this.bar_revealed = false;
                    cx.notify();
                });
            }));
        }
    }

    /// The serial line editor of this pane, kept across reconnects.
    #[cfg(feature = "serial")]
    pub(crate) fn serial_editor(&self) -> Option<dt_mod_serial::SharedEditor> {
        self.serial.editor.clone()
    }

    #[cfg(feature = "serial")]
    pub(crate) fn set_serial_editor(&mut self, editor: dt_mod_serial::SharedEditor) {
        self.serial.editor = Some(editor);
    }

    /// Reconnects later, waiting longer after each failed attempt, as a serial port that was
    /// unplugged may come back. A session that had opened starts again from the shortest wait.
    #[cfg(feature = "serial")]
    pub(crate) fn retry_later(&mut self, cx: &mut Context<Self>) {
        let Some(delay) = self.serial.next_wait(self.backend.attaches()) else {
            return;
        };
        let seconds = delay.as_secs().to_string();
        let line = dt_core::i18n::tr_with("Reconnecting in {seconds} s", &[("seconds", &seconds)]);
        self.bridge.output(&dt_mod_serial::service_line(&line));
        self.serial.timer = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(delay).await;
            let _ = this.update(cx, |this, cx| {
                this.serial.timer = None;
                cx.emit(PaneEvent::RetryDue);
            });
        }));
    }

    /// Stops automatic reconnects until the next [`Self::connect`], as Tabby's
    /// `isDisconnectedByHand`: the session end that follows a disconnect, or a connect attempt
    /// already running that fails, does not retry.
    #[cfg(feature = "serial")]
    pub(crate) fn stop_retry(&mut self) {
        self.serial.suspend();
    }

    /// Writes a status line into the pane, as connection progress.
    pub fn show_line(&self, line: &str) {
        self.bridge.output(format!("\r\n{line}\r\n").as_bytes());
    }

    /// Offers saved passwords at sudo prompts of this pane's SSH session. The workspace looks
    /// them up, so a locked vault can ask for its passphrase.
    #[cfg(feature = "auto-sudo")]
    pub(crate) fn watch_sudo(&mut self, watch: crate::sudo::SudoWatch, cx: &mut Context<Self>) {
        let crate::sudo::SudoWatch {
            state,
            mut prompts,
            target,
        } = watch;
        self.sudo = Some(state);
        cx.spawn(async move |this, cx| {
            while let Some(prompt) = prompts.next().await {
                let user = if prompt.user.is_empty() {
                    target.user.clone()
                } else {
                    prompt.user
                };
                let request = PaneEvent::SudoPrompt {
                    target: dt_mod_ssh::SshTarget {
                        user,
                        ..target.clone()
                    },
                    generation: prompt.generation,
                };
                if this.update(cx, |_, cx| cx.emit(request)).is_err() {
                    break;
                }
            }
        })
        .detach();
    }

    /// Shows the paste hint if the prompt is still current.
    #[cfg(feature = "auto-sudo")]
    pub(crate) fn offer_sudo(&mut self, password: zeroize::Zeroizing<String>, generation: u64) {
        let hint = self
            .sudo
            .as_mut()
            .and_then(|sudo| sudo.offer(password, generation));
        if let Some(hint) = hint {
            self.bridge.output(&hint);
        }
    }

    /// Ends a session that never connected, with a reason shown in the pane.
    pub fn end_connection(&mut self, reason: &str) {
        if self.exit.is_none() {
            self.bridge.output(format!("{reason}\r\n").as_bytes());
            self.bridge.exited(None);
        }
    }

    /// The terminal state, for reads outside the pane (AI tools, save output).
    #[cfg(any(feature = "ai", feature = "save-output"))]
    pub(crate) fn terminal_handle(&self) -> SharedTerminal {
        self.terminal.clone()
    }

    /// The selected text, if any.
    #[cfg(any(feature = "ai", feature = "search-web"))]
    pub(crate) fn selected_text(&self) -> Option<String> {
        let selection = self.selection?;
        let text = self
            .terminal
            .lock()
            .map_or_default(|term| term.selection_text(&selection));
        (!text.is_empty()).then_some(text)
    }

    /// Whether an SSH connection of this pane is open.
    #[cfg(feature = "ssh")]
    pub(crate) fn has_live_ssh(&self) -> bool {
        self.ssh_link
            .as_ref()
            .and_then(|link| link.lock().ok()?.as_ref()?.upgrade())
            .is_some()
    }

    /// The live SSH session of this pane, if any.
    #[cfg(feature = "ssh")]
    pub(crate) fn ssh_session(&self) -> Option<Arc<dt_mod_ssh::SshSession>> {
        self.ssh_link.as_ref()?.lock().ok()?.as_ref()?.upgrade()
    }

    /// The profile this pane started from.
    #[must_use]
    /// How the session ended: `None` while it runs, `Some(None)` without an exit code.
    pub const fn exit_status(&self) -> Option<Option<i32>> {
        self.exit
    }

    #[must_use]
    pub fn profile_id(&self) -> Option<&str> {
        self.profile_id.as_deref()
    }

    /// The command this SSH pane runs instead of the login shell, if any.
    #[cfg(feature = "ssh")]
    pub(crate) fn remote_command(&self) -> Option<&str> {
        self.remote_command.as_deref()
    }

    /// Whether an IME composition is in progress.
    #[must_use]
    pub const fn is_composing(&self) -> bool {
        self.preedit.is_some()
    }

    /// Flashes the pane for 150 ms, as Tabby's visual bell.
    fn flash(&mut self, cx: &mut Context<Self>) {
        if self.bell_flash {
            return;
        }
        self.bell_flash = true;
        cx.spawn(async move |this, cx| {
            cx.background_executor()
                .timer(Duration::from_millis(150))
                .await;
            let _ = this.update(cx, |this, cx| {
                this.bell_flash = false;
                cx.notify();
            });
        })
        .detach();
    }

    /// Tabby's `wordSeparator` for double-click selection.
    pub(crate) fn set_word_separators(&mut self, separators: &str) {
        if let Ok(mut term) = self.terminal.lock() {
            term.set_word_separators(separators);
        }
    }

    /// Uses new highlight rules; `None` turns highlighting off.
    /// With an image, the terminal's own background fill is transparent so the image shows;
    /// the pane below still paints the scheme's color, and colored cells stay opaque.
    fn background_layer(&self) -> (dt_core::theme::Theme, Option<gpui::Img>) {
        use gpui::StyledImage;
        let Some((path, opacity)) = self.background.clone() else {
            return (self.theme, None);
        };
        let theme = dt_core::theme::Theme {
            alpha: 0,
            ..self.theme
        };
        let image = gpui::img(path)
            .absolute()
            .size_full()
            .object_fit(gpui::ObjectFit::Cover)
            .opacity(opacity);
        (theme, Some(image))
    }

    /// Copies each finished command's output to the workspace, for plugins that read it.
    pub(crate) fn set_report_output(&mut self, report: bool) {
        self.report_output = report;
    }

    /// Shows an image behind the text, or the scheme's background alone with `None`.
    pub(crate) fn set_background(
        &mut self,
        background: Option<(std::path::PathBuf, f32)>,
        cx: &mut Context<Self>,
    ) {
        if self.background != background {
            self.background = background;
            cx.notify();
        }
    }

    pub(crate) fn set_highlighter(
        &mut self,
        highlighter: Option<dt_render::Highlighter>,
        cx: &mut Context<Self>,
    ) {
        self.highlighter = highlighter;
        cx.notify();
    }

    /// Applies changed settings.
    pub fn apply_settings(&mut self, settings: PaneSettings, cx: &mut Context<Self>) {
        self.settings = settings;
        self.theme = settings.theme;
        self.apply_cursor_style();
        // The blink timer needs the window: render restarts it.
        self.blink_stale = true;
        cx.notify();
    }

    fn apply_cursor_style(&self) {
        if let Ok(mut term) = self.terminal.lock() {
            term.set_default_cursor(self.settings.cursor_shape(), self.settings.cursor_blink);
        }
    }

    /// Sends a key that a partial hotkey held back.
    pub(crate) fn send_chord(&mut self, chord: &Chord, cx: &mut Context<Self>) {
        let Some(input) = chord_input(chord) else {
            return;
        };
        let modes = self.terminal.lock().map_or_default(|term| {
            let modes = term.modes();
            InputModes {
                application_cursor: modes.application_cursor,
                newline: modes.newline,
            }
        });
        if let Some(bytes) = encode_key(&input, &modes) {
            self.send_user_input(bytes, cx);
        }
    }

    /// Runs a terminal action. Returns whether the id belongs to the pane.
    pub(crate) fn run_action(
        &mut self,
        id: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        match id {
            "copy" => {
                let _ = self.copy_selection(cx);
            }
            "paste" => self.paste(window, cx),
            "scroll-up" => self.scroll_lines(1, cx),
            "scroll-down" => self.scroll_lines(-1, cx),
            "scroll-page-up" => self.scroll_lines(self.page(), cx),
            "scroll-page-down" => self.scroll_lines(-self.page(), cx),
            "scroll-to-top" => {
                let history = self.terminal.lock().map_or(0, |term| term.history_len());
                self.scroll_lines(isize::try_from(history).unwrap_or(isize::MAX), cx);
            }
            "scroll-to-bottom" => {
                if let Ok(mut term) = self.terminal.lock() {
                    term.scroll_to_bottom();
                }
                cx.notify();
            }
            _ => {
                let Some(bytes) = editing_bytes(id) else {
                    return false;
                };
                self.send_user_input(bytes.to_vec(), cx);
            }
        }
        true
    }

    fn watch_activation(window: &mut Window, cx: &mut Context<Self>) -> gpui::Subscription {
        cx.observe_window_activation(window, |view, window, cx| {
            let active = window.is_window_active();
            let _ = view.activity.on_focus(active);
            view.update_blink(window, cx);
            cx.notify();
        })
    }

    /// The pane was dragged into another window: its output, blink and focus follow it there.
    /// The PTY, the grid and the scrollback stay as they are.
    pub(crate) fn move_to_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.shown_in.set(window.window_handle());
        self.activation_watch = Some(Self::watch_activation(window, cx));
        // A watchdog of the old window would never run again: the next wake starts one here.
        self.wake_watchdog = None;
        self.blink_task = None;
        self.update_blink(window, cx);
        cx.notify();
    }

    fn on_wake(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let activity = self.activity.on_output(Instant::now());
        self.drain_terminal(activity, window, cx);
        if self.wake_watchdog.is_none() {
            self.wake_watchdog = Some(cx.spawn_in(window, async move |this, cx| {
                cx.background_executor().timer(WAKE_WATCHDOG).await;
                let _ = this.update_in(cx, |view, window, cx| {
                    view.wake_watchdog = None;
                    view.bridge.watchdog_tick();
                    view.drain_terminal(None, window, cx);
                });
            }));
        }
    }

    fn drain_terminal(
        &mut self,
        activity: Option<Notification>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let events = self
            .terminal
            .lock()
            .map_or_default(|mut term| term.take_events());
        let mut notes: Vec<Notification> = activity.into_iter().collect();
        for event in events {
            match event {
                TermEvent::Title(_) if self.fixed_title => {}
                TermEvent::Title(title) => {
                    let title = if title.is_empty() {
                        "DuskTerm".to_owned()
                    } else {
                        title
                    };
                    self.title.clone_from(&title);
                    cx.emit(PaneEvent::TitleChanged(title));
                }
                TermEvent::Cwd(cwd) => {
                    self.cwd = Some(cwd);
                    cx.emit(PaneEvent::CwdChanged);
                }
                TermEvent::CommandEnd { exit } => {
                    let block = self
                        .terminal
                        .lock()
                        .ok()
                        .and_then(|term| term.last_command_block());
                    let duration = block.as_ref().and_then(|b| b.duration);
                    notes.extend(self.activity.on_command_end(exit, duration));
                    if self.report_output
                        && let Some(block) = block
                    {
                        cx.emit(PaneEvent::CommandFinished(block.output));
                    }
                }
                TermEvent::Notify { title, body } => {
                    let title = if title.is_empty() {
                        self.title.clone()
                    } else {
                        title
                    };
                    if !window.is_window_active() {
                        notes.push(Notification {
                            title: title.clone(),
                            body: body.clone(),
                        });
                    }
                    self.show_notice(title.clone(), body.clone(), cx);
                    cx.emit(PaneEvent::Notified { title, body });
                }
                TermEvent::Bell => match self.settings.bell {
                    Bell::Visual => self.flash(cx),
                    Bell::Notify if !window.is_window_active() => {
                        notes.push(Notification {
                            title: "DuskTerm".to_owned(),
                            body: tr("Terminal bell").to_owned(),
                        });
                    }
                    Bell::Off | Bell::Notify => {}
                },
                _ => {}
            }
        }
        for note in notes.iter().take(1) {
            notify_desktop(note);
        }
        dump_screen(&self.terminal);
        if self.exit.is_none() {
            self.exit = self.bridge.exit_status();
            if self.exit.is_some() {
                cx.emit(PaneEvent::Exited);
            }
        }
        self.update_blink(window, cx);
        cx.notify();
    }

    fn update_blink(&mut self, window: &Window, cx: &mut Context<Self>) {
        let focused = self.focus.is_focused(window);
        self.blink_focused = focused;
        let wanted = blinks(BlinkState {
            window_active: window.is_window_active(),
            focused,
            cursor_blinks: self.exit.is_none()
                && self.terminal.lock().is_ok_and(|term| {
                    let cursor = term.cursor();
                    cursor.visible && cursor.blinking
                }),
        });
        if !wanted {
            self.blink_task = None;
            self.cursor_on = true;
        } else if self.blink_task.is_none() {
            self.blink_task = Some(cx.spawn(async move |this, cx| {
                loop {
                    cx.background_executor().timer(BLINK_INTERVAL).await;
                    let alive = this.update(cx, |view, cx| {
                        view.cursor_on = !view.cursor_on;
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }));
        }
    }

    fn write(&self, bytes: Vec<u8>) {
        self.backend.write(bytes);
    }

    pub(crate) fn send_user_input(&mut self, bytes: Vec<u8>, cx: &mut Context<Self>) {
        if self.exit.is_some() || bytes.is_empty() {
            return;
        }
        #[cfg(feature = "zmodem")]
        if self
            .zmodem
            .as_ref()
            .is_some_and(|zmodem| zmodem.is_active())
        {
            return;
        }
        if self.settings.scroll_on_input
            && let Ok(mut term) = self.terminal.lock()
        {
            term.scroll_to_bottom();
        }
        self.selection = None;
        self.cursor_on = true;
        crate::probe::input();
        self.write(bytes);
        cx.notify();
    }

    fn copy_selection(&self, cx: &mut Context<Self>) -> bool {
        let Some(selection) = self
            .selection
            .as_ref()
            .filter(|selection| !selection.is_empty())
        else {
            return false;
        };
        let text = self
            .terminal
            .lock()
            .map_or_default(|term| term.selection_text(selection));
        if text.is_empty() {
            return false;
        }
        cx.write_to_clipboard(ClipboardItem::new_string(text));
        true
    }

    fn paste(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(text) = cx.read_from_clipboard().and_then(|item| item.text()) else {
            return;
        };
        let text = transform_paste(
            &text,
            self.settings.replace_line_breaks_on_paste,
            self.settings.trim_whitespace_on_paste,
        );
        if text.is_empty() {
            return;
        }
        let bracketed = self.settings.bracketed_paste
            && self
                .terminal
                .lock()
                .is_ok_and(|term| term.modes().bracketed_paste);
        let prepared = prepare_paste(&text, bracketed);
        if !prepared.needs_confirmation || !self.settings.warn_on_multiline_paste {
            self.send_user_input(prepared.bytes, cx);
            return;
        }
        let lines = text.lines().count();
        let preview: String = text
            .lines()
            .take(5)
            .collect::<Vec<_>>()
            .join("\n")
            .chars()
            .take(400)
            .collect();
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Paste {lines} lines into the terminal?"),
            Some(&preview),
            &["Paste", "Cancel"],
            cx,
        );
        let bytes = prepared.bytes;
        cx.spawn(async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |view, cx| view.send_user_input(bytes, cx));
            }
        })
        .detach();
    }

    fn scroll_lines(&self, delta: isize, cx: &mut Context<Self>) {
        if let Ok(mut term) = self.terminal.lock() {
            term.scroll_by(delta);
        }
        cx.notify();
    }

    fn page(&self) -> isize {
        self.geometry.get().map_or(24, |geometry| {
            isize::try_from(geometry.rows.saturating_sub(1).max(1)).unwrap_or(24)
        })
    }

    fn app_shortcut(
        &mut self,
        event: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let keystroke = &event.keystroke;
        let Modifiers {
            control,
            shift,
            platform,
            alt,
            ..
        } = keystroke.modifiers;
        let copy_chord = cfg!(target_os = "macos") && platform;
        match keystroke.key.as_str() {
            "c" if copy_chord => {
                let _ = self.copy_selection(cx);
            }
            "v" if copy_chord => self.paste(window, cx),
            "pageup" if shift && !control && !alt => self.scroll_lines(self.page(), cx),
            "pagedown" if shift && !control && !alt => self.scroll_lines(-self.page(), cx),
            _ => return false,
        }
        true
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        if self.app_shortcut(event, window, cx) {
            cx.stop_propagation();
            return;
        }
        if self.exit.is_some() && self.reconnectable {
            // Tabby reconnects a closed SSH tab on any key.
            if !is_modifier_key(&event.keystroke.key) {
                cx.emit(PaneEvent::ReconnectRequested);
            }
            cx.stop_propagation();
            return;
        }
        if self.exit.is_some() || self.start_error.is_some() {
            if event.keystroke.key == "enter" {
                cx.emit(PaneEvent::CloseRequested);
            }
            cx.stop_propagation();
            return;
        }
        if self.preedit.is_some() {
            return;
        }
        // Keys would corrupt a running transfer. Ctrl+C cancels it, as in Tabby.
        #[cfg(feature = "zmodem")]
        if self
            .zmodem
            .as_ref()
            .is_some_and(|zmodem| zmodem.is_active())
        {
            let held = event.keystroke.modifiers;
            if held.control
                && !held.shift
                && event.keystroke.key == "c"
                && let Some(zmodem) = &self.zmodem
            {
                zmodem.cancel();
            }
            cx.stop_propagation();
            return;
        }
        #[cfg(feature = "auto-sudo")]
        if let Some(sudo) = &mut self.sudo {
            let held = event.keystroke.modifiers;
            let plain_enter = event.keystroke.key == "enter"
                && !held.control
                && !held.alt
                && !held.shift
                && !held.platform;
            match sudo.on_key(plain_enter) {
                crate::sudo::SudoKey::Paste(bytes) => {
                    self.backend.write(bytes.to_vec());
                    cx.stop_propagation();
                    return;
                }
                crate::sudo::SudoKey::Erase(bytes) => self.bridge.output(&bytes),
                crate::sudo::SudoKey::Pass => {}
            }
        }
        let Some(input) = to_key_input(&event.keystroke) else {
            return;
        };
        let modes = self.terminal.lock().map_or_default(|term| {
            let modes = term.modes();
            InputModes {
                application_cursor: modes.application_cursor,
                newline: modes.newline,
            }
        });
        if let Some(bytes) = encode_key(&input, &modes) {
            self.send_user_input(bytes, cx);
            cx.stop_propagation();
        }
    }

    fn report_mouse(&self, input: &MouseInput) -> bool {
        if self.exit.is_some() {
            return false;
        }
        let Ok(term) = self.terminal.lock() else {
            return false;
        };
        let modes = mouse_modes(&term);
        drop(term);
        if modes.level == MouseLevel::Off {
            return false;
        }
        if let Some(bytes) = encode_mouse(input, &modes) {
            self.write(bytes);
        }
        true
    }

    fn selection_kind(event: &MouseDownEvent) -> SelectionKind {
        if event.modifiers.alt {
            return SelectionKind::Block;
        }
        match event.click_count {
            2 => SelectionKind::Word,
            count if count >= 3 => SelectionKind::Line,
            _ => SelectionKind::Cell,
        }
    }

    fn on_mouse_down(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        window.focus(&self.focus);
        cx.emit(PaneEvent::Focused);
        let Some(geometry) = self.geometry.get() else {
            return;
        };
        let (col, row) = geometry.cell_at(event.position);
        if !event.modifiers.shift {
            let button = term_button(event.button);
            let input = MouseInput {
                button,
                action: MouseAction::Press,
                col,
                row,
                mods: mods(event.modifiers),
            };
            if self.report_mouse(&input) {
                self.pressed = Some(button);
                cx.notify();
                return;
            }
        }
        match event.button {
            MouseButton::Left => {
                let Ok(term) = self.terminal.lock() else {
                    return;
                };
                let point = term.point_at(col, row);
                let held = match self.settings.link_modifier {
                    LinkModifier::None => true,
                    LinkModifier::Ctrl => event.modifiers.control,
                    LinkModifier::Alt => event.modifiers.alt,
                    LinkModifier::Shift => event.modifiers.shift,
                    LinkModifier::Meta => event.modifiers.platform,
                };
                // OSC 8 hyperlinks first, then text the linkifier recognizes, as Tabby.
                let url = held
                    .then(|| term.hyperlink_at(point).map(str::to_owned))
                    .flatten()
                    .or_else(|| {
                        (held && self.settings.links)
                            .then(|| {
                                text_link(
                                    &term.display_text(row),
                                    usize::from(col),
                                    self.cwd.as_deref(),
                                )
                            })
                            .flatten()
                    });
                drop(term);
                if let Some(url) = url {
                    crate::open_external(&url, cx);
                    return;
                }
                self.selection = Some(Selection::start(point, Self::selection_kind(event)));
                self.selecting = true;
                cx.notify();
            }
            MouseButton::Right if self.settings.right_click == RightClick::Paste => {
                self.paste(window, cx);
            }
            MouseButton::Middle if self.settings.paste_on_middle_click => self.paste(window, cx),
            _ => {}
        }
    }

    fn on_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.reveal_bar(event, cx);
        // Tabby's focus follows mouse: hovering an inactive pane activates it.
        if self.settings.focus_follows_mouse && !self.focus.is_focused(window) {
            window.focus(&self.focus);
            cx.emit(PaneEvent::Focused);
        }
        // While dragging, the window-level listener handles motion, also outside the window.
        if !self.selecting && self.pressed.is_none() {
            self.handle_mouse_move(event, window, cx);
        }
    }

    fn handle_mouse_move(
        &mut self,
        event: &MouseMoveEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(geometry) = self.geometry.get() else {
            return;
        };
        let (col, row) = geometry.cell_at(event.position);
        if self.selecting {
            let top = f32::from(event.position.y - geometry.bounds.origin.y) < 0.0;
            let bottom = event.position.y > geometry.bounds.origin.y + geometry.bounds.size.height;
            if top {
                self.scroll_lines(1, cx);
            } else if bottom {
                self.scroll_lines(-1, cx);
            }
            if let (Some(selection), Ok(term)) = (self.selection.as_mut(), self.terminal.lock()) {
                selection.update(term.point_at(col, row));
            }
            cx.notify();
            return;
        }
        if !event.modifiers.shift {
            let input = MouseInput {
                button: self.pressed.unwrap_or(TermButton::None),
                action: MouseAction::Motion,
                col,
                row,
                mods: mods(event.modifiers),
            };
            let _ = self.report_mouse(&input);
        }
    }

    fn on_mouse_up(&mut self, event: &MouseUpEvent, _window: &mut Window, cx: &mut Context<Self>) {
        if let (Some(button), Some(geometry)) = (self.pressed.take(), self.geometry.get()) {
            let (col, row) = geometry.cell_at(event.position);
            let input = MouseInput {
                button,
                action: MouseAction::Release,
                col,
                row,
                mods: mods(event.modifiers),
            };
            let _ = self.report_mouse(&input);
            cx.notify();
            return;
        }
        if self.selecting {
            self.selecting = false;
            if self.selection.is_some_and(|selection| selection.is_empty()) {
                self.selection = None;
            } else if self.settings.copy_on_select {
                let _ = self.copy_selection(cx);
            }
            cx.notify();
        }
    }

    fn on_scroll(
        &mut self,
        event: &ScrollWheelEvent,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(geometry) = self.geometry.get() else {
            return;
        };
        let delta = f32::from(event.delta.pixel_delta(px(geometry.metrics.height)).y);
        self.scroll_remainder += delta / geometry.metrics.height;
        #[allow(clippy::cast_possible_truncation, reason = "wheel deltas are small")]
        let lines = self.scroll_remainder.trunc() as isize;
        if lines == 0 {
            return;
        }
        #[allow(clippy::cast_precision_loss, reason = "wheel deltas are small")]
        {
            self.scroll_remainder -= lines as f32;
        }
        let (col, row) = geometry.cell_at(event.position);
        let button = if lines > 0 {
            TermButton::WheelUp
        } else {
            TermButton::WheelDown
        };
        let wheel = MouseInput {
            button,
            action: MouseAction::Press,
            col,
            row,
            mods: mods(event.modifiers),
        };
        if !event.modifiers.shift && self.report_mouse(&wheel) {
            for _ in 1..lines.unsigned_abs().min(8) {
                let _ = self.report_mouse(&wheel);
            }
            return;
        }
        let (alternate, application_cursor) = self.terminal.lock().map_or((false, false), |term| {
            (term.is_alt_screen(), term.modes().application_cursor)
        });
        if alternate {
            let key = if lines > 0 { Key::Up } else { Key::Down };
            let modes = InputModes {
                application_cursor,
                newline: false,
            };
            if let Some(bytes) = encode_key(
                &KeyInput {
                    key,
                    mods: Mods::default(),
                },
                &modes,
            ) {
                self.write(bytes.repeat(lines.unsigned_abs().min(8)));
            }
            return;
        }
        self.scroll_lines(lines, cx);
    }

    const fn is_dragging(&self) -> bool {
        self.selecting || self.pressed.is_some()
    }

    fn banner(&self) -> Option<String> {
        if let Some(error) = &self.start_error {
            return Some(tr_with(
                "Could not start the shell: {error}. Press Enter to close.",
                &[("error", error)],
            ));
        }
        if self.exit.is_some() && self.reconnectable {
            return Some(tr("Session closed. Press any key to reconnect.").to_owned());
        }
        self.exit.map(|code| match code {
            Some(code) => tr_with(
                "Process exited with code {code}. Press Enter to close.",
                &[("code", &code.to_string())],
            ),
            None => tr("Process ended. Press Enter to close.").to_owned(),
        })
    }

    /// The connection toolbar: pinned, it takes its own row above the terminal; unpinned,
    /// hovering the top of the pane shows it over the first rows.
    fn toolbar(&self, cx: &mut Context<Self>) -> (Option<gpui::Div>, Option<gpui::Div>) {
        let pinned = self.pin_toolbar.get();
        let bar = self.connection.as_ref().map(|connection| {
            let view = cx.entity().downgrade();
            let on_click: connection_bar::BarHandler = Rc::new(move |click, window, cx| {
                let _ = view.update(cx, |pane, cx| pane.on_bar_click(click, window, cx));
            });
            connection_bar::render(
                connection,
                self.conn_state(),
                pinned,
                self.settings.sftp,
                &self.theme,
                on_click,
            )
        });
        match bar {
            Some(bar) if pinned => (Some(bar), None),
            Some(bar) if self.bar_revealed => (None, Some(bar.absolute().top_0().left_0())),
            _ => (None, None),
        }
    }

    /// The end-of-session or start error line, at the bottom of the pane.
    /// Shows a notice in the pane's corner for a few seconds; a newer one replaces it.
    pub(crate) fn show_notice(&mut self, title: String, body: String, cx: &mut Context<Self>) {
        dump_notice(&title, &body);
        self.notice = Some((title, body));
        self.notice_task = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(NOTICE_TIME).await;
            let _ = this.update(cx, |this, cx| {
                this.notice = None;
                this.notice_task = None;
                cx.notify();
            });
        }));
        cx.notify();
    }

    /// Shows a desktop notification while the window is not focused.
    #[cfg_attr(not(feature = "harness"), allow(dead_code))]
    pub(crate) fn notify_unfocused(title: &str, body: &str, window: &Window) {
        if !window.is_window_active() {
            notify_desktop(&Notification {
                title: title.to_owned(),
                body: body.to_owned(),
            });
        }
    }

    /// The local process started for this pane, when there is one.
    #[cfg_attr(not(feature = "stats"), allow(dead_code))]
    pub(crate) const fn child_pid(&self) -> Option<u32> {
        self.child_pid
    }

    fn notice_element(&self) -> Option<gpui::Div> {
        let (title, body) = self.notice.as_ref()?;
        // A strip across the pane's top holds the notice on its right, so a narrow pane shrinks
        // the notice (its body wraps, its title ends in an ellipsis) instead of cutting it.
        let notice = div()
            .max_w(px(420.0))
            .min_w_0()
            .px_3()
            .py_2()
            .rounded_md()
            .border_1()
            .border_color(rgb(self.theme.accent))
            .bg(rgb(self.theme.panel))
            .text_color(rgb(self.theme.foreground))
            .font(font(FONT_FAMILY))
            .text_size(px(13.0))
            .flex()
            .flex_col()
            .children((!title.is_empty()).then(|| {
                div()
                    .text_color(rgb(self.theme.accent))
                    .truncate()
                    .child(title.clone())
            }))
            .children((!body.is_empty()).then(|| div().child(body.clone())))
            .children(crate::layout_probe::probe("pane-notice", 12.0));
        Some(
            div()
                .absolute()
                .top_2()
                .left_2()
                .right_2()
                .flex()
                .justify_end()
                .child(notice),
        )
    }

    fn banner_element(&self) -> Option<gpui::Div> {
        self.banner().map(|text| {
            div()
                .absolute()
                .bottom_0()
                .left_0()
                .right_0()
                .px_3()
                .py_1()
                .bg(rgb(self.theme.panel))
                .text_color(rgb(self.theme.accent))
                .font(font(FONT_FAMILY))
                .text_size(px(14.0))
                .child(text)
        })
    }

    /// The text settings the renderer measures and paints with.
    const fn text_style(&self) -> dt_render::TextStyle {
        dt_render::TextStyle {
            font_size: self.settings.font_size,
            line_padding: self.settings.line_padding,
            padding: self.settings.padding,
            minimum_contrast: self.settings.minimum_contrast,
            weight: self.settings.font_weight,
            bold_weight: self.settings.font_weight_bold,
        }
    }

    fn preedit_overlay(&self) -> Option<impl IntoElement> {
        let text = self.preedit.clone()?;
        let geometry = self.geometry.get()?;
        let cursor = self.terminal.lock().ok()?.cursor();
        let metrics = geometry.metrics;
        Some(
            div()
                .absolute()
                .left(px(f32::from(cursor.x) * metrics.width + geometry.padding))
                .top(px(f32::from(cursor.y) * metrics.height + geometry.padding))
                .h(px(metrics.height))
                .bg(rgb(self.theme.panel))
                .text_color(rgb(self.theme.accent))
                .font(font(FONT_FAMILY))
                .text_size(px(metrics.font_size))
                .underline()
                .child(text),
        )
    }
}

impl Render for TerminalPane {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        if self.selection_stale.replace(false) {
            self.selection = None;
            self.selecting = false;
        }
        // The focus moved to or from this pane: its blink starts or stops, the cursor shown.
        if self.blink_stale || self.blink_focused != self.focus.is_focused(window) {
            self.blink_stale = false;
            self.cursor_on = true;
            self.update_blink(window, cx);
        }
        let focused = self.focus.is_focused(window) && window.is_window_active();
        self.shaper
            .borrow_mut()
            .set_ligatures(self.settings.ligatures);
        let (element_theme, image) = self.background_layer();
        let element = TerminalElement::new(
            self.terminal.clone(),
            element_theme,
            self.selection,
            focused,
            self.cursor_on,
            self.text_style(),
            self.geometry.clone(),
            self.on_grid.clone(),
            self.on_painted.clone(),
            self.shaper.clone(),
        )
        .with_highlighter(self.highlighter.clone());
        let entity = cx.entity();
        let drag_view = self.is_dragging().then(|| entity.clone());
        let focus = self.focus.clone();
        let input = canvas(
            |_, _, _| (),
            move |bounds, (), window, cx| {
                window.handle_input(&focus, ElementInputHandler::new(bounds, entity), cx);
                if let Some(view) = drag_view {
                    let moved = view.clone();
                    window.on_mouse_event(move |event: &MouseMoveEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            moved.update(cx, |view, cx| view.handle_mouse_move(event, window, cx));
                        }
                    });
                    window.on_mouse_event(move |event: &MouseUpEvent, phase, window, cx| {
                        if phase == DispatchPhase::Capture {
                            view.update(cx, |view, cx| view.on_mouse_up(event, window, cx));
                        }
                    });
                }
                time_first_frame(window);
                crate::telemetry::paint_end();
                if crate::probe::paint_end() {
                    window.on_next_frame(|_, _| crate::probe::next_frame());
                }
            },
        )
        .absolute()
        .size_full();
        let banner = self.banner_element();
        let (pinned_bar, hover_bar) = self.toolbar(cx);
        let content = div()
            .relative()
            .flex_1()
            .min_h_0()
            .w_full()
            .on_mouse_down(MouseButton::Left, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Right, cx.listener(Self::on_mouse_down))
            .on_mouse_down(MouseButton::Middle, cx.listener(Self::on_mouse_down))
            .on_mouse_move(cx.listener(Self::on_mouse_move))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::on_mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::on_mouse_up))
            .on_scroll_wheel(cx.listener(Self::on_scroll))
            .children(image)
            .child(element)
            .child(input)
            .children(self.preedit_overlay())
            .children(banner)
            .children(self.notice_element())
            .children(self.bell_flash.then(|| {
                div()
                    .absolute()
                    .size_full()
                    .bg(gpui::Hsla::from(rgb(self.theme.terminal_foreground)).opacity(0.15))
            }))
            .children(hover_bar);
        div()
            .flex()
            .flex_col()
            .size_full()
            .bg(crate::chrome::surface(
                self.theme.terminal_background,
                &self.theme,
            ))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .children(pinned_bar)
            .child(content)
    }
}

#[cfg(all(test, feature = "serial"))]
mod tests {
    use super::SerialState;

    #[test]
    fn pane_without_zmodem_does_not_wrap() {
        // New panes wrap their output in the ZMODEM tee only when the module is on; the
        // workspace sets this from the module state.
        assert!(super::PaneSettings::default().zmodem);
        let off = super::PaneSettings {
            zmodem: false,
            ..super::PaneSettings::default()
        };
        assert!(!super::wraps_zmodem(&off));
        let on = super::PaneSettings::default();
        assert_eq!(super::wraps_zmodem(&on), cfg!(feature = "zmodem"));
    }
    use std::time::Duration;

    #[test]
    fn disconnect_by_hand_stops_automatic_reconnects() {
        let mut state = SerialState::default();
        state.begin_connect(0);
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(1)));
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(2)));
        state.suspend();
        // The session end after the disconnect, and a running attempt that then fails.
        assert_eq!(state.next_wait(1), None);
        assert_eq!(state.next_wait(1), None);
        // A new connect, as a manual Reconnect, allows them again from the shortest wait.
        state.begin_connect(1);
        assert_eq!(state.next_wait(1), Some(Duration::from_secs(1)));
    }

    /// Every manual reconnect goes through `disconnect` (`Workspace::restart_connection`),
    /// whose suspend resets the backoff: the next automatic wait starts from 1 s again.
    #[test]
    fn a_manual_reconnect_restarts_the_backoff() {
        let mut state = SerialState::default();
        state.begin_connect(0);
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(1)));
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(2)));
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(4)));
        state.suspend();
        assert_eq!(state.backoff.next_delay(), Duration::from_secs(1));
        state.suspend();
        state.begin_connect(0);
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(1)));
    }

    #[test]
    fn an_opened_session_restarts_the_backoff() {
        let mut state = SerialState::default();
        state.begin_connect(0);
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(1)));
        assert_eq!(state.next_wait(0), Some(Duration::from_secs(2)));
        // The next attempt opened the port (one more attach), then the port went away.
        assert_eq!(state.next_wait(1), Some(Duration::from_secs(1)));
    }
}

#[cfg(test)]
mod sink_tests {
    #![allow(clippy::unwrap_used)]

    use super::{ConnectionSink, next_connection};
    use dt_pty::PtySink;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::{Arc, Mutex};

    #[derive(Default)]
    struct Recorder {
        output: Mutex<Vec<u8>>,
        exited: AtomicBool,
    }

    impl PtySink for Recorder {
        fn output(&self, bytes: &[u8]) {
            self.output.lock().unwrap().extend_from_slice(bytes);
        }

        fn exited(&self, _: Option<i32>) {
            self.exited.store(true, Ordering::Release);
        }
    }

    /// After a reconnect, the replaced session's late output and end never reach the pane,
    /// which already shows the next session; the new one's do.
    #[test]
    fn a_replaced_session_end_does_not_reach_the_next_one() {
        let pane = Arc::new(Recorder::default());
        let mut live = Arc::new(AtomicBool::new(true));
        let old = ConnectionSink {
            inner: pane.clone(),
            live: live.clone(),
        };
        next_connection(&mut live);
        let new = ConnectionSink {
            inner: pane.clone(),
            live: live.clone(),
        };
        old.output(b"old");
        old.exited(None);
        assert!(pane.output.lock().unwrap().is_empty());
        assert!(!pane.exited.load(Ordering::Acquire));
        new.output(b"new");
        assert_eq!(pane.output.lock().unwrap().as_slice(), b"new");
        new.exited(Some(0));
        assert!(pane.exited.load(Ordering::Acquire));
    }

    /// The output log taps the bridge behind the connection gate: a replaced session's late
    /// output is not logged.
    #[cfg(feature = "save-output")]
    #[test]
    fn a_replaced_sessions_late_output_is_not_logged() {
        use crate::bridge::TerminalBridge;
        use dt_term::{Terminal, TerminalConfig};
        let terminal = Arc::new(Mutex::new(Terminal::new(TerminalConfig {
            cols: 20,
            rows: 4,
            scrollback: 10,
        })));
        let bridge = Arc::new(TerminalBridge::new(terminal, || {}));
        let logged = Arc::new(Mutex::new(Vec::new()));
        let copy = logged.clone();
        bridge.set_tap(Some(move |bytes: &[u8]| {
            copy.lock().unwrap().extend_from_slice(bytes);
            true
        }));
        let mut live = Arc::new(AtomicBool::new(true));
        let old = ConnectionSink {
            inner: bridge.clone(),
            live: live.clone(),
        };
        old.output(b"before ");
        next_connection(&mut live);
        let new = ConnectionSink {
            inner: bridge.clone(),
            live: live.clone(),
        };
        old.output(b"late");
        new.output(b"new");
        assert_eq!(logged.lock().unwrap().as_slice(), b"before new");
    }

    #[cfg(unix)]
    fn cat_spawn() -> dt_pty::SpawnConfig {
        dt_pty::SpawnConfig {
            cols: 40,
            rows: 5,
            command: Some(dt_pty::CommandSpec::new("cat", Vec::<String>::new())),
            cwd: None,
            env: Vec::new(),
        }
    }

    #[cfg(unix)]
    fn wait_for(what: &str, done: impl Fn() -> bool) {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(10);
        while !done() {
            assert!(std::time::Instant::now() < deadline, "timed out: {what}");
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
    }

    /// The shell started off the UI thread attaches to the pane's slot, which then sends it
    /// the input typed before it existed.
    #[cfg(unix)]
    #[test]
    fn a_local_shell_started_in_the_background_gets_the_held_input() {
        let pane = Arc::new(Recorder::default());
        let slot = Arc::new(crate::backend::BackendSlot::default());
        slot.write(b"early-typed\n".to_vec());
        let live = AtomicBool::new(true);
        let pid =
            super::start_local(cat_spawn(), pane.clone(), &Arc::downgrade(&slot), &live).unwrap();
        assert!(pid.is_some());
        assert_eq!(slot.attaches(), 1);
        wait_for("the held input echoed", || {
            String::from_utf8_lossy(&pane.output.lock().unwrap()).contains("early-typed")
        });
    }

    /// A pane closed (its slot gone) or disconnected before its shell started never keeps
    /// the shell: the session is dropped and the process ends.
    #[cfg(target_os = "linux")]
    #[test]
    fn a_shell_started_for_a_gone_pane_ends() {
        for gone in [true, false] {
            let slot = Arc::new(crate::backend::BackendSlot::default());
            let weak = Arc::downgrade(&slot);
            if gone {
                drop(slot);
            }
            let live = AtomicBool::new(gone);
            let pid = super::start_local(cat_spawn(), Arc::new(Recorder::default()), &weak, &live)
                .unwrap()
                .unwrap();
            wait_for("the process ended", || {
                std::fs::read_to_string(format!("/proc/{pid}/stat"))
                    .map_or(true, |stat| stat.contains(") Z "))
            });
        }
    }
}

#[cfg(test)]
mod blink_tests {
    use super::{BlinkState, blinks};

    const LIVE: BlinkState = BlinkState {
        window_active: true,
        focused: true,
        cursor_blinks: true,
    };

    #[test]
    fn only_the_focused_pane_of_the_active_window_blinks() {
        assert!(blinks(LIVE));
        // The other panes of the window keep a steady (hollow) cursor: one timer per window.
        assert!(!blinks(BlinkState {
            focused: false,
            ..LIVE
        }));
        assert!(!blinks(BlinkState {
            window_active: false,
            ..LIVE
        }));
        assert!(!blinks(BlinkState {
            cursor_blinks: false,
            ..LIVE
        }));
    }
}
