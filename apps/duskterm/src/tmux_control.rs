//! tmux control mode: a session's windows as tabs and its panes as splits, kept in step both
//! ways.
//!
//! "tmux: Attach in control mode" opens a gateway pane that runs `tmux -CC attach -t =<name>`:
//! a local PTY, or the SSH exec channel of the focused tab's host (`SshConfig.command`), so a
//! password or a host key question is answered in that pane as for any SSH tab. Until tmux's
//! DCS start (`ESC P 1000 p`) its output shows as usual; from there the [`Gateway`] reads it as
//! the control stream on the connection's own reader thread, so no thread is added. The
//! gateway pane is then hidden and every tmux window becomes a tab whose panes write through
//! `send-keys -H` and read their `%output`.
//!
//! The tmux layout decides the splits: `%layout-change` rebuilds a tab's tree from it, keeping
//! the panes that stay. A split, close, focus, rename or new tab in a control tab sends the
//! matching tmux command and waits for tmux's notification to change the tabs. The client size
//! follows the tab area (`refresh-client -C`). Closing a control tab detaches (`detach-client`)
//! and never kills the session. A dropped connection shows the gateway pane again, whose
//! reconnect runs the same `tmux -CC attach`. The session file keeps one entry per client (the
//! session's name and the SSH profile of its host): a restart runs the same attach, which never
//! creates a session, and a session gone meanwhile closes the gateway pane with a notice.
//!
//! Under heavy output each read of the stream reaches a pane as one write, however many
//! `%output` lines it holds.
//!
//! `-CC` rather than `-C`: the transport is a terminal (a PTY, or the SSH channel with a PTY
//! that the login prompts need), and `-CC` turns its echo off and marks where control mode
//! starts and ends.

use std::borrow::Cow;
use std::collections::{HashMap, VecDeque};
use std::fmt::Write as _;
use std::sync::{Arc, Mutex, Weak};

use dt_core::i18n::{tr, tr_with};
use dt_mod_tmux::control::{
    self, ControlCommand, ControlParser, Notification, WindowInfo, command, parse_window_line,
};
use dt_mod_tmux::layout::{LayoutNode, parse_layout};
use dt_pty::{PtySink, TerminalBackend};
use dt_ui::session::{PaneState, TabState, TmuxAttach};
use dt_ui::split::{Axis, Direction, DropZone, PaneId, Shape, SplitTree};
use dt_ui::tabs::TabId;
use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{Context, Entity, Task, Window};

use crate::backend::BackendSlot;
use crate::pane::{PaneOptions, TerminalPane};
use crate::workspace::{PaneSlot, Tab, Workspace};

/// tmux's DCS start in `-CC` mode.
const DCS_START: &[u8] = b"\x1bP1000p";
/// Seconds tmux holds a pane's output before it pauses that pane instead of falling behind.
const PAUSE_AFTER: u32 = 5;

/// What the gateway tells the workspace, from the connection's reader thread.
#[derive(Debug)]
pub(crate) enum Event {
    /// Control mode started.
    Started,
    /// A structural notification: windows, layouts, sessions, focus.
    Notify(Notification),
    /// The reply to [`ControlCommand::ListWindows`].
    Windows(Vec<WindowInfo>),
    /// A control pane changed size.
    PaneResized,
    /// tmux left control mode, with its reason.
    Exit(Option<String>),
    /// The attach failed before control mode, with tmux's last line.
    Failed(Option<String>),
}

/// What a sent command's reply is for. tmux answers commands in order, one block per line.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Pending {
    Ignore,
    Windows,
    Capture(u32),
    Cursor(u32),
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Mode {
    /// Before tmux's DCS: the output is the gateway pane's own.
    Waiting,
    Control,
    /// After `%exit`: the output is the gateway pane's again.
    Ended,
}

struct State {
    mode: Mode,
    parser: ControlParser,
    /// The end of the last chunk while waiting, which may hold the start of the DCS.
    tail: Vec<u8>,
    /// The last line shown while waiting: tmux's message when the attach fails.
    last_line: Vec<u8>,
    /// The line shown after it, while it is being written.
    line: Vec<u8>,
    pending: VecDeque<Pending>,
    /// Captured screens waiting for their cursor reply.
    captures: HashMap<u32, Vec<String>>,
    /// The error tmux answered the attach itself with, before its `%exit`.
    attach_error: Option<String>,
}

impl State {
    fn new() -> Self {
        Self {
            mode: Mode::Waiting,
            parser: ControlParser::new(),
            tail: Vec::new(),
            last_line: Vec::new(),
            line: Vec::new(),
            pending: VecDeque::new(),
            captures: HashMap::new(),
            attach_error: None,
        }
    }

    /// Keeps the last line of text shown while waiting, at most [`MAX_MESSAGE`] bytes.
    fn note_lines(&mut self, bytes: &[u8]) {
        for byte in bytes {
            match byte {
                b'\n' => {
                    let line = self.line.trim_ascii();
                    if !line.is_empty() {
                        self.last_line = line.to_vec();
                    }
                    self.line.clear();
                }
                _ if self.line.len() < MAX_MESSAGE => self.line.push(*byte),
                _ => {}
            }
        }
    }

    /// What tmux said last before the connection ended.
    fn message(&self) -> Option<String> {
        let line = self.line.trim_ascii();
        let line = if line.is_empty() {
            self.last_line.as_slice()
        } else {
            line
        };
        (!line.is_empty()).then(|| String::from_utf8_lossy(line).into_owned())
    }
}

/// The longest message kept from a failed attach.
const MAX_MESSAGE: usize = 512;

/// One control-mode client: the gateway pane's stream read as tmux's control protocol.
pub(crate) struct Gateway {
    state: Mutex<State>,
    /// Where each tmux pane's output goes.
    sinks: Mutex<HashMap<u32, Arc<dyn PtySink>>>,
    /// Each control pane's size in cells, as its view last reported.
    sizes: Mutex<HashMap<u32, (u16, u16)>>,
    /// The gateway pane's input: commands go there.
    writer: Mutex<Weak<BackendSlot>>,
    events: UnboundedSender<Event>,
}

/// What one chunk of the stream asks for once the state lock is released.
#[derive(Default)]
struct Effects {
    passthrough: Vec<u8>,
    /// Each pane's output in this chunk, in order: one write per pane, however many `%output`
    /// lines the chunk holds.
    outputs: Vec<(u32, Vec<u8>)>,
    events: Vec<Event>,
}

impl Effects {
    fn output(&mut self, pane: u32, data: &[u8]) {
        // A chunk holds lines of very few panes: a scan beats a map.
        match self.outputs.iter_mut().find(|(own, _)| *own == pane) {
            Some((_, out)) => out.extend_from_slice(data),
            None => self.outputs.push((pane, data.to_vec())),
        }
    }
}

impl Gateway {
    pub(crate) fn new(events: UnboundedSender<Event>) -> Arc<Self> {
        Arc::new(Self {
            state: Mutex::new(State::new()),
            sinks: Mutex::new(HashMap::new()),
            sizes: Mutex::new(HashMap::new()),
            writer: Mutex::new(Weak::new()),
            events,
        })
    }

    /// The gateway pane's input, where commands are written.
    pub(crate) fn set_writer(&self, slot: Weak<BackendSlot>) {
        if let Ok(mut writer) = self.writer.lock() {
            *writer = slot;
        }
    }

    /// Whether control mode runs.
    pub(crate) fn in_control(&self) -> bool {
        self.state
            .lock()
            .is_ok_and(|state| state.mode == Mode::Control)
    }

    /// Sends commands while control mode runs; nothing otherwise.
    pub(crate) fn send(&self, commands: Vec<ControlCommand>) {
        let Ok(mut state) = self.state.lock() else {
            return;
        };
        if state.mode == Mode::Control {
            self.send_locked(&mut state, commands);
        }
    }

    /// Connects the tmux pane `pane` to `sink`, asks tmux for its screen, and returns the
    /// pane's input.
    pub(crate) fn attach_pane(
        self: &Arc<Self>,
        pane: u32,
        sink: Arc<dyn PtySink>,
    ) -> Arc<dyn TerminalBackend> {
        if let Ok(mut sinks) = self.sinks.lock() {
            sinks.insert(pane, sink);
        }
        self.send(vec![
            ControlCommand::CapturePane(pane),
            ControlCommand::PaneCursor(pane),
        ]);
        Arc::new(PaneBackend {
            pane,
            gateway: Arc::downgrade(self),
        })
    }

    /// Forgets a pane that left the layout.
    pub(crate) fn detach_pane(&self, pane: u32) {
        if let Ok(mut sinks) = self.sinks.lock() {
            sinks.remove(&pane);
        }
        if let Ok(mut sizes) = self.sizes.lock() {
            sizes.remove(&pane);
        }
    }

    /// Reads a chunk of the gateway's stream, on the connection's reader thread.
    fn read(&self, bytes: &[u8], inner: &Arc<dyn PtySink>) {
        let effects = {
            let Ok(mut state) = self.state.lock() else {
                inner.output(bytes);
                return;
            };
            self.read_locked(&mut state, bytes)
        };
        if !effects.passthrough.is_empty() {
            inner.output(&effects.passthrough);
        }
        if !effects.outputs.is_empty() {
            let sinks = self
                .sinks
                .lock()
                .map_or_else(|_| HashMap::new(), |s| s.clone());
            for (pane, data) in effects.outputs {
                if let Some(sink) = sinks.get(&pane) {
                    sink.output(&data);
                }
            }
        }
        for event in effects.events {
            let _ = self.events.unbounded_send(event);
        }
    }

    fn read_locked(&self, state: &mut State, bytes: &[u8]) -> Effects {
        let mut effects = Effects::default();
        let stream = match state.mode {
            Mode::Ended => {
                effects.passthrough.extend_from_slice(bytes);
                return effects;
            }
            Mode::Control => Cow::Borrowed(bytes),
            Mode::Waiting => {
                let mut seen = std::mem::take(&mut state.tail);
                seen.extend_from_slice(bytes);
                if let Some(at) = seen.windows(DCS_START.len()).position(|w| w == DCS_START) {
                    effects.passthrough.extend_from_slice(&seen[..at]);
                    state.mode = Mode::Control;
                    state.parser = ControlParser::new();
                    state.pending.clear();
                    effects.events.push(Event::Started);
                    Cow::Owned(seen.split_off(at))
                } else {
                    // Keep what may be the start of the DCS for the next chunk.
                    let keep = (1..DCS_START.len())
                        .rev()
                        .find(|n| seen.len() >= *n && seen.ends_with(&DCS_START[..*n]))
                        .unwrap_or(0);
                    state.tail = seen.split_off(seen.len() - keep);
                    state.note_lines(&seen);
                    effects.passthrough = seen;
                    return effects;
                }
            }
        };
        let notifications = state.parser.feed(&stream);
        for notification in notifications {
            self.handle(state, notification, &mut effects);
            if state.mode == Mode::Ended {
                break;
            }
        }
        effects
    }

    fn handle(&self, state: &mut State, notification: Notification, effects: &mut Effects) {
        match notification {
            Notification::Output { pane, data }
            | Notification::ExtendedOutput { pane, data, .. } => {
                effects.output(pane, &data);
            }
            Notification::Error { flags, lines, .. } if flags & 1 == 1 => {
                // A failed command still answers in turn; its lines are an error message.
                let pending = state.pending.pop_front();
                if let Some(Pending::Capture(pane) | Pending::Cursor(pane)) = pending {
                    state.captures.remove(&pane);
                }
                tracing::debug!(?pending, error = %lines.join(" "), "tmux command failed");
            }
            Notification::End { flags, lines, .. } if flags & 1 == 1 => {
                // Our commands are answered: the attach worked.
                state.attach_error = None;
                match state.pending.pop_front() {
                    Some(Pending::Windows) => effects.events.push(Event::Windows(
                        lines
                            .iter()
                            .filter_map(|line| parse_window_line(line))
                            .collect(),
                    )),
                    Some(Pending::Capture(pane)) => {
                        state.captures.insert(pane, lines);
                    }
                    Some(Pending::Cursor(pane)) => {
                        let screen = state.captures.remove(&pane).unwrap_or_default();
                        let cursor = control::parse_cursor(&lines);
                        effects.output(pane, &control::repaint(&screen, cursor));
                    }
                    _ => {}
                }
            }
            Notification::Error { lines, .. } => {
                // The attach's own command failed (a missing session): `%exit` follows.
                state.attach_error = Some(lines.join(" ")).filter(|text| !text.is_empty());
            }
            Notification::Begin { .. }
            | Notification::End { .. }
            | Notification::SessionsChanged
            | Notification::PaneModeChanged(_)
            | Notification::Continue(_) => {}
            Notification::Unknown(line) => {
                tracing::trace!(%line, "tmux control line not read");
            }
            Notification::Pause(pane) => {
                tracing::debug!(pane, "tmux paused a pane");
                // A flooding pane was paused: resume it and redraw it from tmux's screen, as
                // what it printed meanwhile was dropped.
                self.send_locked(
                    state,
                    vec![
                        ControlCommand::Continue(pane),
                        ControlCommand::CapturePane(pane),
                        ControlCommand::PaneCursor(pane),
                    ],
                );
            }
            Notification::Exit(reason) => {
                state.mode = Mode::Ended;
                state.pending.clear();
                state.captures.clear();
                effects.events.push(match state.attach_error.take() {
                    Some(error) => Event::Failed(Some(error)),
                    None => Event::Exit(reason),
                });
            }
            other => effects.events.push(Event::Notify(other)),
        }
    }

    /// [`Self::send`] with the state lock held. The bytes are written under it, so the replies'
    /// order is the queue's.
    fn send_locked(&self, state: &mut State, commands: Vec<ControlCommand>) {
        let mut bytes = Vec::new();
        for cmd in commands {
            let pending = match &cmd {
                ControlCommand::ListWindows => Pending::Windows,
                ControlCommand::CapturePane(pane) => Pending::Capture(*pane),
                ControlCommand::PaneCursor(pane) => Pending::Cursor(*pane),
                _ => Pending::Ignore,
            };
            let line = command(cmd);
            for _ in line.iter().filter(|b| **b == b'\n') {
                state.pending.push_back(pending);
            }
            bytes.extend(line);
        }
        if bytes.is_empty() {
            return;
        }
        let slot = self.writer.lock().ok().and_then(|writer| writer.upgrade());
        if let Some(slot) = slot {
            slot.write(bytes);
        }
    }

    /// The gateway's connection ended with `code`: the next one starts from the DCS again. tmux
    /// failing before control mode (an exit status, not a dropped connection) is reported with
    /// its message: the session may be gone.
    fn lost(&self, code: Option<i32>) {
        if let Ok(mut state) = self.state.lock() {
            if state.mode == Mode::Waiting && code.is_some_and(|code| code != 0) {
                let _ = self.events.unbounded_send(Event::Failed(state.message()));
            }
            *state = State::new();
        }
        if let Ok(mut sinks) = self.sinks.lock() {
            sinks.clear();
        }
        if let Ok(mut sizes) = self.sizes.lock() {
            sizes.clear();
        }
    }
}

/// The gateway pane's output: its own until control mode starts, then the control stream.
pub(crate) struct GatewaySink {
    pub(crate) inner: Arc<dyn PtySink>,
    pub(crate) gateway: Arc<Gateway>,
}

impl PtySink for GatewaySink {
    fn output(&self, bytes: &[u8]) {
        self.gateway.read(bytes, &self.inner);
    }

    fn exited(&self, code: Option<i32>) {
        self.gateway.lost(code);
        self.inner.exited(code);
    }
}

/// A control pane's input and size, sent to tmux.
struct PaneBackend {
    pane: u32,
    gateway: Weak<Gateway>,
}

impl TerminalBackend for PaneBackend {
    fn write(&self, bytes: Vec<u8>) {
        if let Some(gateway) = self.gateway.upgrade() {
            gateway.send(vec![ControlCommand::SendKeys {
                pane: self.pane,
                bytes,
            }]);
        }
    }

    fn resize(&self, cols: u16, rows: u16) {
        let Some(gateway) = self.gateway.upgrade() else {
            return;
        };
        let changed = gateway
            .sizes
            .lock()
            .is_ok_and(|mut sizes| sizes.insert(self.pane, (cols, rows)) != Some((cols, rows)));
        if changed {
            // The grid was resized here and the pane there: tmux's screen is the true one, so
            // the pane is redrawn from it instead of keeping a reflow of the old size.
            gateway.send(vec![
                ControlCommand::CapturePane(self.pane),
                ControlCommand::PaneCursor(self.pane),
            ]);
            let _ = gateway.events.unbounded_send(Event::PaneResized);
        }
    }
}

/// The tmux window a tab shows.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct TmuxTab {
    pub(crate) client: u64,
    pub(crate) window: u32,
}

/// A control client and what the workspace shows of it.
pub(crate) struct TmuxClient {
    id: u64,
    /// Held by the gateway pane: gone with it.
    gateway: Weak<Gateway>,
    /// The gateway pane while control mode runs, out of the tab bar.
    hidden: Option<PaneSlot>,
    session: Option<u32>,
    /// What tmux last said is current: the session's window, each window's pane.
    current_window: Option<u32>,
    active_panes: HashMap<u32, u32>,
    sent_size: Option<(u16, u16)>,
    /// The last laid-out pane's cell size and padding: what a layout's fit needs before its
    /// panes are laid out.
    cell_box: Option<((f32, f32), f32)>,
    /// The next window list is the first since control mode started.
    first_list: bool,
    /// The user closed a tab: the coming `%exit` is no news.
    detaching: bool,
    /// The session's name, and the SSH profile of its host: what the session file keeps.
    name: String,
    host: Option<String>,
    /// Restored from the session file and not attached yet: a failed attach closes the gateway
    /// pane with a notice.
    restored: bool,
    _events: Task<()>,
}

/// How tmux's cells and the tab's pixels meet, so that a control pane is as big there as here.
/// tmux gives each border between two panes a cell; here the dividers lie over the panes, and
/// every pane spends pixels on its padding and, when shown, its header bar.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct CellFit {
    /// A cell's width and height.
    pub(crate) cell: (f32, f32),
    /// Padding on each side of a pane's grid.
    pub(crate) padding: f32,
    /// The header bar's height, 0 while hidden.
    pub(crate) bar: f32,
}

/// Pixels each pane of a split gets beyond its cells, so that laying the panes out to whole
/// pixels never takes a row from one.
const FIT_MARGIN: f32 = 1.0;

impl CellFit {
    /// The pixels a lone pane spends beyond its cells, across and down.
    pub(crate) fn leaf(&self) -> (f32, f32) {
        let padding = 2.0 * self.padding;
        (padding, padding + self.bar)
    }

    /// The pixels a split spends beyond its cells: along the split, its children's with a
    /// margin each, less the cells tmux's borders take; across it, its widest child's.
    pub(crate) fn split(&self, side_by_side: bool, children: &[(f32, f32)]) -> (f32, f32) {
        let borders = f32::from(u16::try_from(children.len().saturating_sub(1)).unwrap_or(0));
        let along = |pick: fn(&(f32, f32)) -> f32, cell: f32| {
            children
                .iter()
                .map(|child| pick(child) + FIT_MARGIN)
                .sum::<f32>()
                - borders * cell
        };
        let across = |pick: fn(&(f32, f32)) -> f32| children.iter().map(pick).fold(0.0, f32::max);
        if side_by_side {
            (along(|child| child.0, self.cell.0), across(|child| child.1))
        } else {
            (across(|child| child.0), along(|child| child.1, self.cell.1))
        }
    }

    /// The pixels a split's child with `overhead` takes along the split for `cells` of tmux's.
    pub(crate) fn weight(&self, side_by_side: bool, cells: u16, overhead: (f32, f32)) -> f32 {
        if side_by_side {
            f32::from(cells) * self.cell.0 + overhead.0 + FIT_MARGIN
        } else {
            f32::from(cells) * self.cell.1 + overhead.1 + FIT_MARGIN
        }
    }

    /// The client size that fits `area` (width, height) once a layout spent `overhead`.
    pub(crate) fn grid(&self, area: (f32, f32), overhead: (f32, f32)) -> (u16, u16) {
        let cells = |available: f32, cell: f32| {
            let cells = if cell > 0.0 {
                (available / cell).floor()
            } else {
                1.0
            };
            // Clamped to u16 first: the cast cannot truncate.
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cells = cells.clamp(1.0, f32::from(u16::MAX)) as u16;
            cells
        };
        (
            cells(area.0 - overhead.0, self.cell.0),
            cells(area.1 - overhead.1, self.cell.1),
        )
    }
}

/// The pixels a tmux layout spends beyond its cells under `fit`.
fn layout_overhead(node: &LayoutNode, fit: &CellFit) -> (f32, f32) {
    match node {
        LayoutNode::Pane { .. } => fit.leaf(),
        LayoutNode::Split { vertical, children } => {
            let parts: Vec<_> = children
                .iter()
                .map(|(child, _)| layout_overhead(child, fit))
                .collect();
            fit.split(*vertical, &parts)
        }
    }
}

/// Which pane of a layout keeps or gets which slot. With a fit, each child of a split takes
/// the pixels its tmux cells need, bar and padding included, so the tab's panes hold tmux's
/// grids; without one, tmux's cells are the ratios.
fn shape_of<T>(
    node: &LayoutNode,
    fit: Option<&CellFit>,
    slot_for: &mut impl FnMut(u32) -> T,
) -> Shape<T> {
    match node {
        LayoutNode::Pane { id, .. } => Shape::Leaf(slot_for(*id)),
        LayoutNode::Split { vertical, children } => Shape::Split {
            // tmux's `{…}` (vertical dividers) puts panes side by side: DuskTerm's horizontal.
            axis: if *vertical {
                Axis::Horizontal
            } else {
                Axis::Vertical
            },
            ratios: children
                .iter()
                .map(|(child, size)| {
                    fit.map_or(f32::from(*size), |fit| {
                        fit.weight(*vertical, *size, layout_overhead(child, fit))
                    })
                })
                .collect(),
            children: children
                .iter()
                .map(|(child, _)| shape_of(child, fit, slot_for))
                .collect(),
        },
    }
}

/// How a pane moves from one tab to another, from the control clients the two tabs belong to
/// (`None`: a local tab).
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum CrossMove {
    /// Two local tabs: the pane moves here.
    Local,
    /// Two tabs of one control client, so of one tmux session: tmux moves it.
    Tmux,
    /// A tmux pane into another session or a local tab, or a local pane into a tmux tab.
    Refuse,
}

pub(crate) const fn cross_tab_move(from: Option<u64>, to: Option<u64>) -> CrossMove {
    match (from, to) {
        (None, None) => CrossMove::Local,
        (Some(from), Some(to)) if from == to => CrossMove::Tmux,
        _ => CrossMove::Refuse,
    }
}

/// The tmux command for tmux pane `pane` dropped on `zone` of tmux pane `target`.
pub(crate) const fn move_command(pane: u32, target: u32, zone: DropZone) -> ControlCommand {
    match zone {
        DropZone::Edge(side) => ControlCommand::MovePane {
            pane,
            target,
            vertical: matches!(side, Direction::Left | Direction::Right),
            before: matches!(side, Direction::Left | Direction::Up),
        },
        DropZone::Center => ControlCommand::SwapPane { pane, target },
    }
}

/// Real-key flows read the control tabs through this file: one `name:panes` line per tab.
fn dump_tabs(workspace: &Workspace, cx: &gpui::App) {
    let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_TMUX") else {
        return;
    };
    let mut text = String::new();
    for (_, tab) in workspace.tabs.iter() {
        if tab.tmux.is_some() {
            let name = tab.custom_title.clone().unwrap_or_default();
            let _ = writeln!(text, "{name}:{}", tab.tree.len());
        }
    }
    let gateway_shown = workspace.tabs.iter().any(|(_, tab)| {
        tab.tree
            .ids()
            .iter()
            .filter_map(|id| tab.tree.get(*id))
            .any(|slot| slot.pane.read(cx).tmux_gateway().is_some())
    });
    if gateway_shown {
        text.push_str("gateway\n");
    }
    // Beside it, each control pane's grid here: `%id colsxrows`, to compare with tmux's.
    let mut sizes = String::new();
    for (_, tab) in workspace.tabs.iter().filter(|(_, tab)| tab.tmux.is_some()) {
        for slot in tab.tree.ids().iter().filter_map(|id| tab.tree.get(*id)) {
            let pane = slot.pane.read(cx);
            if let (Some(id), Some((cols, rows))) = (pane.tmux_pane(), pane.cell_size()) {
                let _ = writeln!(sizes, "%{id} {cols}x{rows}");
            }
        }
    }
    let mut sizes_path = path.clone();
    sizes_path.push(".sizes");
    let _ = std::fs::write(sizes_path, sizes);
    let _ = std::fs::write(path, text);
}

impl Workspace {
    /// "tmux: Attach in control mode" chose `name`: here when `host` is `None`, else on that
    /// SSH profile's host.
    pub(crate) fn attach_tmux_control(
        &mut self,
        name: &str,
        host: Option<&str>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (send, mut events) = unbounded();
        let gateway = Gateway::new(send);
        let id = self.tmux_next;
        self.tmux_next += 1;
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this
                    .update_in(cx, |this, window, cx| {
                        this.on_tmux_event(id, event, window, cx);
                    })
                    .is_err()
                {
                    return;
                }
            }
            // The gateway pane is gone, and the client with it.
            let _ = this.update_in(cx, |this, window, cx| this.end_tmux(id, None, window, cx));
        });
        self.tmux_clients.push(TmuxClient {
            id,
            gateway: Arc::downgrade(&gateway),
            hidden: None,
            session: None,
            current_window: None,
            active_panes: HashMap::new(),
            sent_size: None,
            cell_box: None,
            first_list: true,
            detaching: false,
            name: name.to_owned(),
            host: host.map(str::to_owned),
            restored: false,
            _events: task,
        });
        let args = dt_mod_tmux::control_args(name, false);
        match host {
            Some(host) => self.open_host_control(host, &args, gateway, window, cx),
            None => self.open_local_control(args, gateway, window, cx),
        }
    }

    /// Attaches a control client kept in the session file: to the same session, here or on
    /// the same SSH profile's host. tmux is never asked to create the session. Returns whether
    /// a tab opened for it.
    pub(crate) fn restore_tmux_control(
        &mut self,
        attach: &TmuxAttach,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if !self.module_enabled("tmux") {
            return false;
        }
        let before = self.tabs.len();
        self.attach_tmux_control(&attach.session, attach.host.as_deref(), window, cx);
        if let Some(client) = self.tmux_clients.last_mut() {
            client.restored = true;
        }
        self.tabs.len() > before
    }

    /// What the session file keeps for `tab` when it shows a control client: one entry per
    /// client, with the client's id. A gateway pane in the tab bar (logging in, or after a
    /// dropped connection) counts as its client; a client being detached is not kept.
    pub(crate) fn tmux_saved(&self, tab: &Tab, cx: &gpui::App) -> Option<(u64, TabState)> {
        let client = if let Some(link) = tab.tmux {
            self.tmux_clients.iter().find(|c| c.id == link.client)?
        } else {
            let gateway = tab
                .tree
                .ids()
                .into_iter()
                .find_map(|pane| tab.tree.get(pane)?.pane.read(cx).tmux_gateway().cloned())?;
            self.tmux_clients.iter().find(|client| {
                client
                    .gateway
                    .upgrade()
                    .is_some_and(|own| Arc::ptr_eq(&own, &gateway))
            })?
        };
        if client.detaching {
            return None;
        }
        Some((
            client.id,
            TabState {
                title: None,
                color: None,
                focused: 0,
                // A build that does not restore control tabs opens a shell here instead.
                layout: dt_ui::session::LayoutNode::Pane {
                    pane: PaneState::default(),
                },
                tmux: Some(TmuxAttach {
                    session: client.name.clone(),
                    host: client.host.clone(),
                }),
            },
        ))
    }

    /// The attach failed with `reason` (tmux's error, before or right after control mode
    /// started). A restored client's session is gone: its gateway pane closes with a notice.
    /// Any other attach ends as control mode does, its pane keeping what tmux printed.
    fn tmux_failed(
        &mut self,
        id: u64,
        reason: Option<String>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(client) = self.tmux_client(id) else {
            return;
        };
        if !client.restored {
            self.end_tmux(id, Some(reason), window, cx);
            return;
        }
        let name = dt_mod_tmux::display_name(&client.name);
        if let Some(gateway) = self.tmux_gateway_of(id)
            && let Some((tab, _, _)) = self.tmux_gateway_pane(&gateway, cx)
        {
            drop(self.tabs.close(tab));
        }
        self.end_tmux(id, None, window, cx);
        let message = match reason {
            Some(reason) => tr_with(
                "tmux session {name} could not be restored: {reason}",
                &[
                    ("name", &name),
                    ("reason", &dt_mod_tmux::display_name(&reason)),
                ],
            ),
            None => tr_with(
                "tmux session {name} could not be restored",
                &[("name", &name)],
            ),
        };
        // A window left without tabs gets a shell, not closed: it was just opened.
        if self.tabs.is_empty() {
            self.open_tab(PaneOptions::default(), window, cx);
        } else {
            self.after_change(window, cx);
        }
        dump_tabs(self, cx);
        crate::tmux::notice(self, &message, window, cx);
    }

    fn open_local_control(
        &mut self,
        args: Vec<String>,
        gateway: Arc<Gateway>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tmux) = crate::tmux::local_tmux() else {
            crate::tmux::notice(self, tr("tmux is not installed"), window, cx);
            return;
        };
        let program = tmux
            .to_str()
            .map_or_else(|| "tmux".to_owned(), str::to_owned);
        let mut command = dt_pty::CommandSpec::new(program, args);
        command.env_remove = crate::tmux::NESTED
            .iter()
            .map(|name| (*name).to_owned())
            .collect();
        let options = PaneOptions {
            command: Some(command),
            title: Some("tmux".to_owned()),
            tmux_gateway: Some(gateway),
            ..PaneOptions::default()
        };
        self.open_tab(options, window, cx);
    }

    #[cfg_attr(not(feature = "ssh"), allow(clippy::unused_self))]
    fn open_host_control(
        &mut self,
        host: &str,
        args: &[String],
        gateway: Arc<Gateway>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "ssh")]
        if let Some(profile) = self
            .profiles()
            .into_iter()
            .find(|profile| profile.id == host && profile.ssh.is_some())
        {
            let command = dt_mod_tmux::shell_command(args);
            self.begin_ssh_control(profile, command, gateway, window, cx);
        }
        #[cfg(not(feature = "ssh"))]
        let _ = (host, args, gateway, window, cx);
    }

    fn tmux_client(&mut self, id: u64) -> Option<&mut TmuxClient> {
        self.tmux_clients.iter_mut().find(|client| client.id == id)
    }

    fn tmux_gateway_of(&self, id: u64) -> Option<Arc<Gateway>> {
        self.tmux_clients
            .iter()
            .find(|client| client.id == id)?
            .gateway
            .upgrade()
    }

    /// The tabs of client `id`, with their windows.
    fn tmux_tabs(&self, id: u64) -> Vec<(TabId, u32)> {
        self.tabs
            .iter()
            .filter_map(|(tab_id, tab)| {
                tab.tmux
                    .filter(|link| link.client == id)
                    .map(|link| (tab_id, link.window))
            })
            .collect()
    }

    fn tmux_tab_of(&self, id: u64, window_id: u32) -> Option<TabId> {
        self.tmux_tabs(id)
            .into_iter()
            .find(|(_, window)| *window == window_id)
            .map(|(tab, _)| tab)
    }

    fn on_tmux_event(
        &mut self,
        id: u64,
        event: Event,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            Event::Started => self.tmux_started(id, cx),
            Event::Windows(windows) => self.tmux_windows(id, &windows, window, cx),
            Event::Notify(notification) => self.tmux_notify(id, notification, window, cx),
            Event::PaneResized => {
                self.tmux_sync_size(id, cx);
                dump_tabs(self, cx);
            }
            Event::Exit(reason) => self.end_tmux(id, Some(reason), window, cx),
            Event::Failed(reason) => self.tmux_failed(id, reason, window, cx),
        }
    }

    /// Control mode started: the client takes the gateway pane's size and lists the windows.
    fn tmux_started(&mut self, id: u64, cx: &mut Context<Self>) {
        let Some(gateway) = self.tmux_gateway_of(id) else {
            return;
        };
        let shown = self.tmux_gateway_pane(&gateway, cx);
        let size = shown
            .as_ref()
            .and_then(|(_, _, pane)| pane.read(cx).cell_size());
        let cell_box = shown.and_then(|(_, _, pane)| pane.read(cx).cell_box());
        if let Some(client) = self.tmux_client(id) {
            client.first_list = true;
            client.sent_size = size;
            client.cell_box = client.cell_box.or(cell_box);
        }
        let mut commands = Vec::new();
        if let Some((cols, rows)) = size {
            commands.push(ControlCommand::Resize { cols, rows });
        }
        commands.push(ControlCommand::PauseAfter(PAUSE_AFTER));
        commands.push(ControlCommand::ListWindows);
        gateway.send(commands);
    }

    /// The tab and pane showing `gateway`, while it is in the tab bar.
    fn tmux_gateway_pane(
        &self,
        gateway: &Arc<Gateway>,
        cx: &gpui::App,
    ) -> Option<(TabId, PaneId, Entity<TerminalPane>)> {
        self.tabs.iter().find_map(|(tab_id, tab)| {
            tab.tree.ids().into_iter().find_map(|pane_id| {
                let slot = tab.tree.get(pane_id)?;
                slot.pane
                    .read(cx)
                    .tmux_gateway()
                    .is_some_and(|own| Arc::ptr_eq(own, gateway))
                    .then(|| (tab_id, pane_id, slot.pane.clone()))
            })
        })
    }

    /// A window list: tabs are added, updated and removed to match it.
    fn tmux_windows(
        &mut self,
        id: u64,
        windows: &[WindowInfo],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gateway) = self.tmux_gateway_of(id) else {
            return;
        };
        let first = self.tmux_client(id).is_some_and(|client| {
            for info in windows {
                client.active_panes.insert(info.window, info.pane);
                if info.active {
                    client.current_window = Some(info.window);
                }
            }
            // The session answered: a later failure is no longer a gone session.
            client.restored = false;
            std::mem::take(&mut client.first_list)
        });
        // The tab shown before, and the gateway's tab, which the windows replace.
        let shown = self.tabs.active_id();
        let gateway_tab = first
            .then(|| self.tmux_gateway_pane(&gateway, cx).map(|(tab, _, _)| tab))
            .flatten();
        let mut added = Vec::new();
        for (tab, window_id) in self.tmux_tabs(id) {
            if !windows.iter().any(|info| info.window == window_id) {
                self.drop_tmux_tab(tab, &gateway, cx);
            }
        }
        for info in windows {
            let Ok(layout) = parse_layout(&info.layout) else {
                tracing::debug!(layout = %info.layout, "tmux layout not read");
                continue;
            };
            let tab = if let Some(tab) = self.tmux_tab_of(id, info.window) {
                tab
            } else {
                let pane = self.spawn_tmux_pane(&gateway, info.pane, window, cx);
                let tab = self.tabs.add(Tab {
                    tree: SplitTree::new(pane),
                    custom_title: None,
                    color: None,
                    tmux: Some(TmuxTab {
                        client: id,
                        window: info.window,
                    }),
                });
                added.push(tab);
                tab
            };
            if let Some(tab) = self.tabs.get_mut(tab) {
                tab.custom_title = Some(info.name.clone());
            }
            self.apply_tmux_layout(id, tab, &layout, &gateway, window, cx);
        }
        if first {
            // The gateway pane leaves the tab bar once the windows are there, which take its
            // place in it (a restored session keeps its spot among the other tabs).
            if let Some(tab) = gateway_tab
                && self.tabs.get(tab).is_some_and(|tab| tab.tree.len() == 1)
            {
                for new in &added {
                    let at = self.tabs.iter().position(|(own, _)| own == tab);
                    if let Some(at) = at {
                        self.tabs.move_to(*new, at);
                    }
                }
                if let Some(mut gateway_tab) = self.tabs.close(tab) {
                    let slot = gateway_tab.tree.take_values().pop();
                    if let Some(client) = self.tmux_client(id) {
                        client.hidden = slot;
                    }
                }
            }
            // The session's window is shown if the gateway was; otherwise the tab that was.
            if let Some(shown) = shown.filter(|shown| gateway_tab.is_some_and(|tab| tab != *shown))
            {
                self.tabs.activate(shown);
            } else {
                let current = self
                    .tmux_client(id)
                    .and_then(|client| client.current_window);
                if let Some(tab) = current.and_then(|current| self.tmux_tab_of(id, current)) {
                    self.tabs.activate(tab);
                }
                self.settings_selected = false;
            }
        }
        self.after_change(window, cx);
        dump_tabs(self, cx);
    }

    fn spawn_tmux_pane(
        &self,
        gateway: &Arc<Gateway>,
        pane: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> PaneSlot {
        let options = PaneOptions {
            title: Some("tmux".to_owned()),
            tmux_pane: Some((gateway.clone(), pane)),
            ..PaneOptions::default()
        };
        self.spawn_slot(options, window, cx)
    }

    /// Rebuilds a tab's splits from a tmux layout, keeping the panes that stay.
    fn apply_tmux_layout(
        &mut self,
        id: u64,
        tab_id: TabId,
        layout: &LayoutNode,
        gateway: &Arc<Gateway>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get_mut(tab_id) else {
            return;
        };
        let window_id = tab.tmux.map(|link| link.window);
        let mut kept: HashMap<u32, PaneSlot> = tab
            .tree
            .take_values()
            .into_iter()
            .filter_map(|slot| {
                let pane = slot.pane.read(cx).tmux_pane()?;
                Some((pane, slot))
            })
            .collect();
        let cell_box = kept
            .values()
            .find_map(|slot| slot.pane.read(cx).cell_box())
            .or_else(|| {
                self.tmux_clients
                    .iter()
                    .find(|client| client.id == id)
                    .and_then(|client| client.cell_box)
            });
        let fit = cell_box.map(|cell_box| self.cell_fit(cell_box, layout.panes().len()));
        let shape = shape_of(layout, fit.as_ref(), &mut |pane| {
            kept.remove(&pane)
                .unwrap_or_else(|| self.spawn_tmux_pane(gateway, pane, window, cx))
        });
        for pane in kept.keys() {
            gateway.detach_pane(*pane);
        }
        let focus = window_id.and_then(|window_id| {
            self.tmux_client(id)
                .and_then(|client| client.active_panes.get(&window_id).copied())
        });
        let app: &gpui::App = cx;
        let tree = SplitTree::from_shape(shape, |slot| {
            focus.is_some() && slot.pane.read(app).tmux_pane() == focus
        });
        if let (Some(tab), Some(tree)) = (self.tabs.get_mut(tab_id), tree) {
            tab.tree = tree;
        }
    }

    /// Removes a control tab whose window is gone.
    fn drop_tmux_tab(&mut self, tab: TabId, gateway: &Arc<Gateway>, cx: &gpui::App) {
        if let Some(mut tab) = self.tabs.close(tab) {
            for slot in tab.tree.take_values() {
                if let Some(pane) = slot.pane.read(cx).tmux_pane() {
                    gateway.detach_pane(pane);
                }
            }
        }
    }

    fn tmux_notify(
        &mut self,
        id: u64,
        notification: Notification,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(gateway) = self.tmux_gateway_of(id) else {
            return;
        };
        match notification {
            Notification::WindowAdd(_) => gateway.send(vec![ControlCommand::ListWindows]),
            Notification::WindowClose(window_id) => {
                if let Some(tab) = self.tmux_tab_of(id, window_id) {
                    self.drop_tmux_tab(tab, &gateway, cx);
                    self.after_tmux_close(window, cx);
                }
            }
            Notification::WindowRenamed {
                window: window_id,
                name,
            } => {
                if let Some(tab) = self
                    .tmux_tab_of(id, window_id)
                    .and_then(|tab| self.tabs.get_mut(tab))
                {
                    tab.custom_title = Some(name);
                }
                self.after_change(window, cx);
                dump_tabs(self, cx);
            }
            Notification::LayoutChange {
                window: window_id,
                layout,
            } => {
                if let (Some(tab), Ok(layout)) =
                    (self.tmux_tab_of(id, window_id), parse_layout(&layout))
                {
                    self.apply_tmux_layout(id, tab, &layout, &gateway, window, cx);
                    self.after_change(window, cx);
                    dump_tabs(self, cx);
                }
            }
            Notification::SessionChanged { session, name } => {
                let switched = self.tmux_client(id).is_some_and(|client| {
                    let switched = client.session.is_some_and(|old| old != session);
                    client.session = Some(session);
                    // The session file keeps the session the client is on now.
                    if !name.is_empty() {
                        client.name = name;
                    }
                    if switched {
                        client.first_list = true;
                        client.active_panes.clear();
                    }
                    switched
                });
                if switched {
                    for (tab, _) in self.tmux_tabs(id) {
                        self.drop_tmux_tab(tab, &gateway, cx);
                    }
                    gateway.send(vec![ControlCommand::ListWindows]);
                }
            }
            Notification::SessionWindowChanged {
                session,
                window: window_id,
            } => {
                let ours = self.tmux_client(id).is_some_and(|client| {
                    let ours = client.session == Some(session);
                    if ours {
                        client.current_window = Some(window_id);
                    }
                    ours
                });
                // Followed only while one of this session's tabs is the one shown.
                let showing = self
                    .tabs
                    .active()
                    .and_then(|tab| tab.tmux)
                    .is_some_and(|link| link.client == id);
                if ours
                    && showing
                    && let Some(tab) = self.tmux_tab_of(id, window_id)
                {
                    self.tabs.activate(tab);
                    self.after_change(window, cx);
                }
            }
            Notification::SessionRenamed(name) => {
                if let Some(client) = self.tmux_client(id)
                    && !name.is_empty()
                {
                    client.name = name;
                }
            }
            Notification::WindowPaneChanged {
                window: window_id,
                pane,
            } => self.tmux_pane_changed(id, window_id, pane, window, cx),
            _ => {}
        }
    }

    /// tmux moved a window's focus to `pane`.
    fn tmux_pane_changed(
        &mut self,
        id: u64,
        window_id: u32,
        pane: u32,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(client) = self.tmux_client(id) {
            client.active_panes.insert(window_id, pane);
        }
        if let Some(tab) = self
            .tmux_tab_of(id, window_id)
            .and_then(|tab| self.tabs.get_mut(tab))
        {
            let target = tab.tree.ids().into_iter().find(|pane_id| {
                tab.tree
                    .get(*pane_id)
                    .is_some_and(|slot| slot.pane.read(cx).tmux_pane() == Some(pane))
            });
            if let Some(target) = target {
                tab.tree.focus(target);
            }
        }
        self.after_change(window, cx);
    }

    /// After a control tab closed: the window may have no tab left.
    fn after_tmux_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        dump_tabs(self, cx);
        if self.tabs.is_empty() {
            self.on_no_tabs(window, cx);
        } else {
            self.after_change(window, cx);
        }
    }

    /// tmux left control mode (`reason` is `Some`), or the gateway pane is gone (`None`): the
    /// control tabs close, with a notice unless the user detached.
    fn end_tmux(
        &mut self,
        id: u64,
        reason: Option<Option<String>>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(position) = self.tmux_clients.iter().position(|client| client.id == id) else {
            return;
        };
        let tabs = self.tmux_tabs(id);
        let client = self.tmux_clients.remove(position);
        let had_tabs = !tabs.is_empty();
        for (tab, _) in tabs {
            drop(self.tabs.close(tab));
        }
        // The hidden gateway pane goes with the client: its tmux client exits or its
        // channel closes.
        drop(client.hidden);
        // `%exit` only comes once control mode ran; the tabs may already be gone with the
        // session's last window.
        if let Some(reason) = reason
            && !client.detaching
        {
            let message = match reason.filter(|reason| !reason.is_empty()) {
                Some(reason) => tr_with(
                    "tmux control mode ended: {reason}",
                    &[("reason", &dt_mod_tmux::display_name(&reason))],
                ),
                None => tr("tmux control mode ended").to_owned(),
            };
            crate::tmux::notice(self, &message, window, cx);
        }
        if had_tabs {
            self.after_tmux_close(window, cx);
        } else {
            dump_tabs(self, cx);
        }
    }

    /// Handles an event of a hidden gateway pane, which has no tab. Returns whether `pane` is
    /// one. A dropped connection shows the gateway pane again, so it can reconnect.
    pub(crate) fn tmux_hidden_pane_event(
        &mut self,
        pane: &Entity<TerminalPane>,
        event: &crate::pane::PaneEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(position) = self.tmux_clients.iter().position(|client| {
            client
                .hidden
                .as_ref()
                .is_some_and(|slot| &slot.pane == pane)
        }) else {
            return false;
        };
        if *event != crate::pane::PaneEvent::Exited {
            return true;
        }
        let id = self.tmux_clients[position].id;
        let tabs = self.tmux_tabs(id);
        for (tab, _) in tabs {
            drop(self.tabs.close(tab));
        }
        let client = &mut self.tmux_clients[position];
        client.session = None;
        client.current_window = None;
        client.active_panes.clear();
        client.sent_size = None;
        client.first_list = true;
        if let Some(slot) = client.hidden.take() {
            self.tabs.add(Tab {
                tree: SplitTree::new(slot),
                custom_title: None,
                color: None,
                tmux: None,
            });
        }
        self.after_change(window, cx);
        dump_tabs(self, cx);
        true
    }

    /// The active tab's tmux window and the gateway of its client.
    fn active_tmux(&self) -> Option<(TmuxTab, Arc<Gateway>)> {
        let link = self.tabs.active()?.tmux?;
        Some((link, self.tmux_gateway_of(link.client)?))
    }

    /// The tmux pane of a control tab's pane.
    fn tmux_pane_of(&self, tab: TabId, pane: PaneId, cx: &gpui::App) -> Option<u32> {
        self.tabs
            .get(tab)?
            .tree
            .get(pane)?
            .pane
            .read(cx)
            .tmux_pane()
    }

    /// A split in a control tab asks tmux, whose layout then splits the tab. Returns whether
    /// the active tab is one.
    /// `target` is the pane to split, else the focused one.
    pub(crate) fn tmux_split(
        &mut self,
        target: Option<PaneId>,
        direction: Direction,
        cx: &gpui::App,
    ) -> bool {
        let Some((_, gateway)) = self.active_tmux() else {
            return false;
        };
        let pane = self.tabs.active_id().and_then(|tab| {
            let target = target.or_else(|| self.tabs.get(tab)?.tree.focused())?;
            self.tmux_pane_of(tab, target, cx)
        });
        if let Some(pane) = pane {
            gateway.send(vec![ControlCommand::SplitPane {
                pane,
                vertical: matches!(direction, Direction::Left | Direction::Right),
            }]);
        }
        true
    }

    /// A pane of a control tab dropped on another asks tmux to move or swap it; the
    /// `%layout-change` that follows rebuilds the tab. Returns whether `tab` is a control tab.
    pub(crate) fn tmux_move_pane(
        &mut self,
        tab: TabId,
        moved: PaneId,
        target: PaneId,
        zone: DropZone,
        cx: &gpui::App,
    ) -> bool {
        let Some(link) = self.tabs.get(tab).and_then(|tab| tab.tmux) else {
            return false;
        };
        if let (Some(gateway), Some(pane), Some(target)) = (
            self.tmux_gateway_of(link.client),
            self.tmux_pane_of(tab, moved, cx),
            self.tmux_pane_of(tab, target, cx),
        ) && pane != target
        {
            gateway.send(vec![move_command(pane, target, zone)]);
        }
        true
    }

    /// A pane dragged to the tab bar (`to` is `NewTab`) or onto another tab, when a control tab
    /// is either end: tmux breaks the pane out to a window of its own (`break-pane`) or joins it
    /// to the other tab's window, right of its active pane (`join-pane`), and its notifications
    /// rebuild the tabs. A move into another session or between tmux and a local tab is refused
    /// with a notice. Returns whether the move was handled here.
    pub(crate) fn tmux_move_to_tab(
        &mut self,
        tab: TabId,
        pane: PaneId,
        to: dt_ui::pane_move::Destination,
        cx: &mut Context<Self>,
    ) -> bool {
        use dt_ui::pane_move::Destination;
        let client_of = |id: TabId| {
            self.tabs
                .get(id)
                .and_then(|tab| tab.tmux)
                .map(|link| link.client)
        };
        let from = client_of(tab);
        let dest = match to {
            Destination::NewTab => from,
            Destination::Tab(other) => client_of(other),
        };
        match cross_tab_move(from, dest) {
            CrossMove::Local => return false,
            CrossMove::Refuse => {
                self.refuse_pane_move(tab, pane, from.is_some(), cx);
                return true;
            }
            CrossMove::Tmux => {}
        }
        let (Some(gateway), Some(moved)) = (
            from.and_then(|client| self.tmux_gateway_of(client)),
            self.tmux_pane_of(tab, pane, cx),
        ) else {
            return true;
        };
        let command = match to {
            Destination::NewTab => self
                .tabs
                .get(tab)
                .is_some_and(|tab| tab.tree.len() >= 2)
                .then_some(ControlCommand::BreakPane(moved)),
            Destination::Tab(other) => self
                .tabs
                .get(other)
                .and_then(|other_tab| other_tab.tree.focused())
                .and_then(|focused| self.tmux_pane_of(other, focused, cx))
                .map(|target| ControlCommand::JoinPane {
                    pane: moved,
                    target,
                }),
        };
        if let Some(command) = command {
            gateway.send(vec![command]);
        }
        true
    }

    /// A pane of a control tab dropped outside the window: tmux has no window of the app to
    /// show it in, so the move is refused with a notice. Returns whether it was refused.
    pub(crate) fn tmux_refuses_window(
        &mut self,
        tab: TabId,
        pane: PaneId,
        cx: &mut Context<Self>,
    ) -> bool {
        let refused = self.tabs.get(tab).is_some_and(|tab| tab.tmux.is_some());
        if refused {
            self.refuse_pane_move(tab, pane, true, cx);
        }
        refused
    }

    /// The notice on a pane whose move was refused.
    fn refuse_pane_move(&self, tab: TabId, pane: PaneId, from_tmux: bool, cx: &mut Context<Self>) {
        let body = if from_tmux {
            tr("A tmux pane moves only between tabs of its own tmux session")
        } else {
            tr("Only a pane of the same tmux session can join a tmux tab")
        };
        if let Some(slot) = self.tabs.get(tab).and_then(|tab| tab.tree.get(pane)) {
            slot.pane.update(cx, |pane, cx| {
                pane.show_notice(tr("Pane not moved").to_owned(), body.to_owned(), cx);
            });
        }
    }

    /// Closing a control pane kills it in tmux. Returns whether `tab` is a control tab.
    pub(crate) fn tmux_close_pane(&mut self, tab: TabId, pane: PaneId, cx: &gpui::App) -> bool {
        let Some(link) = self.tabs.get(tab).and_then(|tab| tab.tmux) else {
            return false;
        };
        if let (Some(gateway), Some(pane)) = (
            self.tmux_gateway_of(link.client),
            self.tmux_pane_of(tab, pane, cx),
        ) {
            gateway.send(vec![ControlCommand::KillPane(pane)]);
        }
        true
    }

    /// Closing a control tab detaches the client; the session stays. Returns whether `tab` is
    /// a control tab.
    pub(crate) fn tmux_close_tab(
        &mut self,
        tab: TabId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(link) = self.tabs.get(tab).and_then(|tab| tab.tmux) else {
            return false;
        };
        let gateway = self.tmux_gateway_of(link.client);
        if let Some(client) = self.tmux_client(link.client) {
            client.detaching = true;
        }
        match gateway.filter(|gateway| gateway.in_control()) {
            Some(gateway) => gateway.send(vec![ControlCommand::Detach]),
            // Nobody to tell: the tabs go now.
            None => self.end_tmux(link.client, Some(None), window, cx),
        }
        true
    }

    /// A new tab while a control tab is shown is a new tmux window. Returns whether it was.
    pub(crate) fn tmux_new_window(&mut self) -> bool {
        let Some((_, gateway)) = self.active_tmux() else {
            return false;
        };
        gateway.send(vec![ControlCommand::NewWindow]);
        true
    }

    /// Renaming a control tab renames its window; tmux's notification sets the title.
    pub(crate) fn tmux_rename(&mut self, name: &str) -> bool {
        let Some((link, gateway)) = self.active_tmux() else {
            return false;
        };
        if !name.is_empty() {
            gateway.send(vec![ControlCommand::RenameWindow {
                window: link.window,
                name: name.to_owned(),
            }]);
        }
        true
    }

    /// Tells tmux the window and pane the user moved to, unless tmux already has them.
    pub(crate) fn tmux_sync_focus(&mut self, cx: &gpui::App) {
        let Some((link, gateway)) = self.active_tmux() else {
            return;
        };
        let pane = self.tabs.active_id().and_then(|tab| {
            let focused = self.tabs.get(tab)?.tree.focused()?;
            self.tmux_pane_of(tab, focused, cx)
        });
        let Some(client) = self.tmux_client(link.client) else {
            return;
        };
        let mut commands = Vec::new();
        if client.current_window != Some(link.window) {
            client.current_window = Some(link.window);
            commands.push(ControlCommand::SelectWindow(link.window));
        }
        if let Some(pane) = pane
            && client.active_panes.get(&link.window) != Some(&pane)
        {
            client.active_panes.insert(link.window, pane);
            commands.push(ControlCommand::SelectPane(pane));
        }
        if !commands.is_empty() {
            gateway.send(commands);
        }
        self.tmux_sync_size(link.client, cx);
    }

    /// The fit of a control tab of `panes` panes whose cells and padding are `cell_box`.
    fn cell_fit(&self, cell_box: ((f32, f32), f32), panes: usize) -> CellFit {
        let bar = crate::pane_bar::shown(self.config.terminal.pane_header, panes);
        CellFit {
            cell: cell_box.0,
            padding: cell_box.1,
            bar: if bar {
                crate::pane_bar::BAR_HEIGHT
            } else {
                0.0
            },
        }
    }

    /// Gives tmux the shown control tab's size, when it changed: the grid the whole tab area
    /// holds once its panes' bars, padding and tmux's borders are counted ([`CellFit`]), as
    /// tmux lays a window out in the client's size. It depends on the area, the font and the
    /// shape of the splits, never on their sizes, so tmux's answer cannot start another resize.
    fn tmux_sync_size(&mut self, id: u64, cx: &gpui::App) {
        let Some(tab) = self.tabs.active() else {
            return;
        };
        if tab.tmux.is_none_or(|link| link.client != id) {
            return;
        }
        let area = self.content.get();
        let Some(cell_box) = tab
            .tree
            .focused()
            .and_then(|pane| tab.tree.get(pane))
            .and_then(|slot| slot.pane.read(cx).cell_box())
        else {
            return;
        };
        let fit = self.cell_fit(cell_box, tab.tree.len());
        let Some(overhead) = tab
            .tree
            .fold_layout(&mut |_| fit.leaf(), &mut |axis, parts| {
                fit.split(axis == Axis::Horizontal, &parts)
            })
        else {
            return;
        };
        let size = fit.grid(
            (f32::from(area.size.width), f32::from(area.size.height)),
            overhead,
        );
        let gateway = self.tmux_gateway_of(id);
        if let Some(client) = self.tmux_client(id) {
            client.cell_box = Some(cell_box);
        }
        if let (Some(client), Some(gateway)) = (self.tmux_client(id), gateway)
            && client.sent_size != Some(size)
        {
            client.sent_size = Some(size);
            gateway.send(vec![ControlCommand::Resize {
                cols: size.0,
                rows: size.1,
            }]);
        }
    }

    /// A divider of a control tab moved by hand: tmux gets the grid the pane now holds under
    /// its bar, and its layout then sets every pane of the window.
    pub(crate) fn tmux_pane_resized(&mut self, pane: PaneId, cx: &gpui::App) {
        let Some((_, gateway)) = self.active_tmux() else {
            return;
        };
        let Some(tab_id) = self.tabs.active_id() else {
            return;
        };
        let Some(tab) = self.tabs.get(tab_id) else {
            return;
        };
        let Some((_, rect)) = tab.tree.layout().into_iter().find(|(id, _)| *id == pane) else {
            return;
        };
        let Some(slot) = tab.tree.get(pane) else {
            return;
        };
        let bar = if crate::pane_bar::shown(self.config.terminal.pane_header, tab.tree.len()) {
            crate::pane_bar::BAR_HEIGHT
        } else {
            0.0
        };
        let area = self.content.get().size;
        let bounds = gpui::Bounds::new(
            gpui::Point::default(),
            gpui::size(
                area.width * rect.w,
                (area.height * rect.h - gpui::px(bar)).max(gpui::px(0.0)),
            ),
        );
        let Some((cols, rows)) = slot.pane.read(cx).grid_for(bounds) else {
            return;
        };
        let Some(tmux_pane) = self.tmux_pane_of(tab_id, pane, cx) else {
            return;
        };
        gateway.send(vec![ControlCommand::ResizePane {
            pane: tmux_pane,
            cols,
            rows,
        }]);
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]

    use super::*;
    use futures::channel::mpsc::{UnboundedReceiver, unbounded};

    #[derive(Default)]
    struct Recorder {
        out: Mutex<Vec<u8>>,
    }

    impl PtySink for Recorder {
        fn output(&self, bytes: &[u8]) {
            self.out.lock().unwrap().extend_from_slice(bytes);
        }

        fn exited(&self, _: Option<i32>) {}
    }

    #[derive(Default)]
    struct Wire {
        sent: Mutex<Vec<u8>>,
    }

    impl TerminalBackend for Wire {
        fn write(&self, bytes: Vec<u8>) {
            self.sent.lock().unwrap().extend(bytes);
        }

        fn resize(&self, _: u16, _: u16) {}
    }

    struct Rig {
        gateway: Arc<Gateway>,
        sink: GatewaySink,
        screen: Arc<Recorder>,
        wire: Arc<Wire>,
        _slot: Arc<BackendSlot>,
        events: UnboundedReceiver<Event>,
    }

    fn rig() -> Rig {
        let (send, events) = unbounded();
        let gateway = Gateway::new(send);
        let slot = Arc::new(BackendSlot::default());
        let wire = Arc::new(Wire::default());
        slot.attach(wire.clone());
        gateway.set_writer(Arc::downgrade(&slot));
        let screen = Arc::new(Recorder::default());
        let sink = GatewaySink {
            inner: screen.clone(),
            gateway: gateway.clone(),
        };
        Rig {
            gateway,
            sink,
            screen,
            wire,
            _slot: slot,
            events,
        }
    }

    fn drain(events: &mut UnboundedReceiver<Event>) -> Vec<Event> {
        std::iter::from_fn(|| events.try_recv().ok()).collect()
    }

    fn sent(rig: &Rig) -> String {
        String::from_utf8(std::mem::take(&mut *rig.wire.sent.lock().unwrap())).unwrap()
    }

    #[test]
    fn a_pane_moves_between_tabs_of_one_client_only() {
        // Local tabs move locally; tabs of one control client ask tmux; anything else is
        // refused with a notice.
        assert_eq!(cross_tab_move(None, None), CrossMove::Local);
        assert_eq!(cross_tab_move(Some(1), Some(1)), CrossMove::Tmux);
        assert_eq!(cross_tab_move(Some(1), Some(2)), CrossMove::Refuse);
        assert_eq!(cross_tab_move(Some(1), None), CrossMove::Refuse);
        assert_eq!(cross_tab_move(None, Some(1)), CrossMove::Refuse);
    }

    #[test]
    fn a_pane_drop_is_the_matching_tmux_command() {
        use dt_ui::split::DropZone;
        let dock = |side| move_command(1, 4, DropZone::Edge(side));
        assert_eq!(
            dock(Direction::Left),
            ControlCommand::MovePane {
                pane: 1,
                target: 4,
                vertical: true,
                before: true
            }
        );
        assert_eq!(
            dock(Direction::Right),
            ControlCommand::MovePane {
                pane: 1,
                target: 4,
                vertical: true,
                before: false
            }
        );
        assert_eq!(
            dock(Direction::Up),
            ControlCommand::MovePane {
                pane: 1,
                target: 4,
                vertical: false,
                before: true
            }
        );
        assert_eq!(
            dock(Direction::Down),
            ControlCommand::MovePane {
                pane: 1,
                target: 4,
                vertical: false,
                before: false
            }
        );
        assert_eq!(
            move_command(1, 4, DropZone::Center),
            ControlCommand::SwapPane { pane: 1, target: 4 }
        );
        // The wire form of each.
        assert_eq!(
            command(dock(Direction::Up)),
            b"move-pane -v -b -s %1 -t %4\n"
        );
    }

    #[test]
    fn the_stream_is_the_panes_own_until_the_dcs() {
        let mut rig = rig();
        rig.sink.output(b"password: ok\r\nwelcome\x1bP10");
        assert_eq!(&*rig.screen.out.lock().unwrap(), b"password: ok\r\nwelcome");
        assert!(!rig.gateway.in_control());
        rig.sink
            .output(b"00p%begin 1 1 0\n%end 1 1 0\n%window-add @3\n");
        assert!(rig.gateway.in_control());
        let events = drain(&mut rig.events);
        assert!(matches!(events[0], Event::Started));
        assert!(matches!(
            events[1],
            Event::Notify(Notification::WindowAdd(3))
        ));
        // Nothing of the control stream reaches the gateway's screen.
        assert_eq!(&*rig.screen.out.lock().unwrap(), b"password: ok\r\nwelcome");
        rig.sink.output(b"%exit\n\x1b\\$ ");
        assert!(matches!(drain(&mut rig.events)[..], [Event::Exit(None)]));
        rig.sink.output(b"bye\r\n");
        assert!(rig.screen.out.lock().unwrap().ends_with(b"bye\r\n"));
        // A connection that ends starts over at the next DCS.
        rig.sink.exited(Some(0));
        rig.sink.output(b"\x1bP1000p");
        assert!(rig.gateway.in_control());
    }

    #[test]
    fn panes_read_their_output_and_replies_find_their_command() {
        let mut rig = rig();
        rig.sink.output(b"\x1bP1000p%begin 1 1 0\n%end 1 1 0\n");
        let pane = Arc::new(Recorder::default());
        let input = rig.gateway.attach_pane(4, pane.clone());
        rig.gateway.send(vec![ControlCommand::ListWindows]);
        assert_eq!(
            sent(&rig),
            "capture-pane -p -e -J -t %4\ndisplay-message -p -t %4 '#{cursor_x} #{cursor_y}'\n\
             list-windows -F '#{window_id} #{window_active} #{pane_id} #{window_layout} #{window_name}'\n"
        );
        // Output that comes between the replies goes to its pane at once.
        rig.sink
            .output(b"%output %4 late\\015\\012\n%output %9 nobody\n");
        rig.sink
            .output(b"%begin 2 10 1\nscreen one\nscreen two\n%end 2 10 1\n");
        rig.sink.output(b"%begin 2 11 1\n3 1\n%end 2 11 1\n");
        rig.sink
            .output(b"%begin 2 12 1\n@1 1 %4 b25f,80x24,0,0,4 shell\n%end 2 12 1\n");
        let shown = String::from_utf8(pane.out.lock().unwrap().clone()).unwrap();
        assert!(
            shown.starts_with("late\r\n\x1b[0m\x1b[H\x1b[2J"),
            "{shown:?}"
        );
        assert!(
            shown.contains("screen one\r\n\x1b[0mscreen two"),
            "{shown:?}"
        );
        assert!(shown.ends_with("\x1b[2;4H"), "{shown:?}");
        let events = drain(&mut rig.events);
        assert!(
            matches!(&events[..], [Event::Started, Event::Windows(windows)] if windows[0].name == "shell" && windows[0].pane == 4),
            "{events:?}"
        );
        // Typing goes out as hex; a resize is reported once.
        input.write(b"ls\r".to_vec());
        assert_eq!(sent(&rig), "send-keys -t %4 -H 6c 73 0d\n");
        input.resize(100, 30);
        input.resize(100, 30);
        assert_eq!(rig.gateway.sizes.lock().unwrap().get(&4), Some(&(100, 30)));
        assert!(matches!(drain(&mut rig.events)[..], [Event::PaneResized]));
        // A resized pane is redrawn from tmux's screen, once.
        assert_eq!(
            sent(&rig),
            "capture-pane -p -e -J -t %4
display-message -p -t %4 '#{cursor_x} #{cursor_y}'
"
        );
        rig.sink.output(
            b"%begin 3 13 1
%end 3 13 1
%begin 3 14 1
0 0
%end 3 14 1
",
        );
        // The send-keys reply is waited for, then a paused pane is resumed and redrawn.
        rig.sink.output(b"%begin 3 15 1\n%end 3 15 1\n%pause %4\n");
        assert_eq!(
            sent(&rig),
            "refresh-client -A '%4:continue'\ncapture-pane -p -e -J -t %4\n\
             display-message -p -t %4 '#{cursor_x} #{cursor_y}'\n"
        );
    }

    #[test]
    fn an_attach_that_fails_before_control_mode_says_why() {
        // tmux's own error ends the connection before its DCS: a restored tab whose session is
        // gone. A connection that drops (no exit status) or that ran control mode is not that.
        let mut rig = rig();
        rig.sink.output(b"\r\ncan't find session: ctl\r\n");
        rig.sink.exited(Some(1));
        assert!(
            matches!(&drain(&mut rig.events)[..], [Event::Failed(Some(reason))] if reason == "can't find session: ctl"),
        );
        rig.sink.output(b"no route\r\n");
        rig.sink.exited(None);
        assert!(drain(&mut rig.events).is_empty());
        rig.sink.output(b"\x1bP1000p%exit\n\x1b\\");
        rig.sink.exited(Some(1));
        assert!(matches!(
            &drain(&mut rig.events)[..],
            [Event::Started, Event::Exit(None)]
        ));
        // `tmux -CC attach` to a missing session starts control mode, answers its own attach
        // with an error, then exits: that is a failed attach too.
        rig.sink.output(
            b"\x1bP1000p%begin 17 314 0\r\ncan't find session: ctl\r\n%error 17 314 0\r\n%exit\r\n\x1b\\",
        );
        assert!(
            matches!(&drain(&mut rig.events)[..], [Event::Started, Event::Failed(Some(reason))] if reason == "can't find session: ctl"),
        );
    }

    /// `%output` lines as tmux writes them, for `data`, `line` bytes of data per line.
    fn encode_output(pane: u32, data: &[u8], line: usize) -> Vec<u8> {
        let mut out = Vec::new();
        for part in data.chunks(line) {
            out.extend_from_slice(format!("%output %{pane} ").as_bytes());
            for byte in part {
                if *byte < b' ' || *byte == b'\\' {
                    out.extend_from_slice(format!("\\{byte:03o}").as_bytes());
                } else {
                    out.push(*byte);
                }
            }
            out.push(b'\n');
        }
        out
    }

    #[derive(Default)]
    struct Counter {
        out: Mutex<Vec<u8>>,
        calls: Mutex<usize>,
    }

    impl PtySink for Counter {
        fn output(&self, bytes: &[u8]) {
            self.out.lock().unwrap().extend_from_slice(bytes);
            *self.calls.lock().unwrap() += 1;
        }

        fn exited(&self, _: Option<i32>) {}
    }

    #[test]
    fn heavy_output_reaches_its_pane_whole_and_in_few_writes() {
        // A `cat` of a big file: every byte arrives in order, and each read of the stream is at
        // most one write per pane, however many `%output` lines it holds (tmux writes a line
        // per pane read, often a few hundred bytes).
        let mut rig = rig();
        rig.sink.output(b"\x1bP1000p");
        let (one, two) = (Arc::new(Counter::default()), Arc::new(Counter::default()));
        let _ = rig.gateway.attach_pane(1, one.clone());
        let _ = rig.gateway.attach_pane(2, two.clone());
        // The two panes' first screens: an empty capture and its cursor each.
        rig.sink
            .output(b"%begin 1 1 1\n%end 1 1 1\n%begin 1 2 1\n0 0\n%end 1 2 1\n");
        rig.sink
            .output(b"%begin 1 3 1\n%end 1 3 1\n%begin 1 4 1\n0 0\n%end 1 4 1\n");
        let (start_one, start_two) = (one.out.lock().unwrap().len(), two.out.lock().unwrap().len());
        let (calls_one, calls_two) = (*one.calls.lock().unwrap(), *two.calls.lock().unwrap());
        let text: Vec<u8> = (0..8 * 1024 * 1024u32)
            .map(|i| match i % 120 {
                118 => b'\r',
                119 => b'\n',
                n if n % 37 == 0 => b'\\',
                n => b'!' + u8::try_from(n % 90).unwrap(),
            })
            .collect();
        let mut stream = encode_output(1, &text[..text.len() / 2], 300);
        stream.extend(encode_output(2, &text[..4096], 300));
        stream.extend(encode_output(1, &text[text.len() / 2..], 300));
        let mut reads = 0;
        for chunk in stream.chunks(65_536) {
            rig.sink.output(chunk);
            reads += 1;
        }
        assert!(
            one.out.lock().unwrap()[start_one..] == text[..],
            "pane 1 lost output"
        );
        assert!(two.out.lock().unwrap()[start_two..] == text[..4096]);
        let writes =
            *one.calls.lock().unwrap() - calls_one + *two.calls.lock().unwrap() - calls_two;
        assert!(writes <= reads + 2, "{writes} writes for {reads} reads");
        assert!(
            drain(&mut rig.events)
                .iter()
                .all(|e| matches!(e, Event::Started))
        );
    }

    #[test]
    fn nothing_is_sent_outside_control_mode() {
        let rig = rig();
        rig.gateway.send(vec![ControlCommand::Detach]);
        assert_eq!(sent(&rig), "");
    }

    /// tmux's and the tab's cells for two panes split along one axis, `extent` pixels long
    /// there: tmux lays out the client size the fit asks for, the tab lays out the weights the
    /// fit gives, each pane losing half a pixel to rounding.
    fn two_panes(fit: &CellFit, extent: f32, side_by_side: bool) -> [(u16, u16); 2] {
        let leaf = fit.leaf();
        let root = fit.split(side_by_side, &[leaf, leaf]);
        let area = if side_by_side {
            (extent, 600.0)
        } else {
            (800.0, extent)
        };
        let grid = fit.grid(area, root);
        let total = if side_by_side { grid.0 } else { grid.1 };
        // tmux gives the border between the two a cell.
        let first = (total - 1) / 2;
        let tmux = [first, total - 1 - first];
        let weights = tmux.map(|cells| fit.weight(side_by_side, cells, leaf));
        let sum: f32 = weights.iter().sum();
        let (cell, spent) = if side_by_side {
            (fit.cell.0, leaf.0)
        } else {
            (fit.cell.1, leaf.1)
        };
        let local = weights.map(|weight| {
            let pixels = extent * weight / sum - 0.5;
            #[allow(clippy::cast_possible_truncation, clippy::cast_sign_loss)]
            let cells = ((pixels - spent) / cell).floor() as u16;
            cells
        });
        [(tmux[0], local[0]), (tmux[1], local[1])]
    }

    const FITS: [CellFit; 4] = [
        CellFit {
            cell: (8.4, 17.0),
            padding: 4.0,
            bar: 24.0,
        },
        CellFit {
            cell: (9.0, 18.6),
            padding: 0.0,
            bar: 24.0,
        },
        CellFit {
            cell: (7.8, 15.0),
            padding: 6.0,
            bar: 0.0,
        },
        CellFit {
            cell: (8.0, 16.0),
            padding: 0.0,
            bar: 0.0,
        },
    ];

    #[test]
    fn a_lone_pane_asks_tmux_for_the_rows_under_its_bar() {
        for fit in FITS {
            for height in 200..1400 {
                #[allow(clippy::cast_precision_loss)]
                let height = height as f32 + 0.25;
                let (_, rows) = fit.grid((800.0, height), fit.leaf());
                let local = dt_render::grid_size(
                    gpui::size(gpui::px(800.0), gpui::px(height - fit.bar)),
                    gpui::size(gpui::px(fit.cell.0), gpui::px(fit.cell.1)),
                    fit.padding,
                )
                .1;
                assert_eq!(rows, local, "{fit:?} at {height} px");
            }
        }
    }

    #[test]
    fn stacked_panes_are_as_tall_in_tmux_as_in_the_tab() {
        for fit in FITS {
            for height in 200..1400 {
                #[allow(clippy::cast_precision_loss)]
                let height = height as f32;
                for (tmux, local) in two_panes(&fit, height, false) {
                    assert_eq!(tmux, local, "{fit:?} at {height} px");
                }
            }
        }
    }

    #[test]
    fn side_by_side_panes_are_as_wide_in_tmux_as_in_the_tab() {
        for fit in FITS {
            for width in 300..2000 {
                #[allow(clippy::cast_precision_loss)]
                let width = width as f32;
                for (tmux, local) in two_panes(&fit, width, true) {
                    assert_eq!(tmux, local, "{fit:?} at {width} px");
                }
            }
        }
    }

    #[test]
    fn a_split_spends_its_children_pixels_less_the_border_cells() {
        let fit = FITS[0];
        let leaf = fit.leaf();
        assert_eq!(leaf, (8.0, 32.0));
        let stack = fit.split(false, &[leaf, leaf, leaf]);
        assert_eq!(stack, (8.0, 3.0 * (32.0 + 1.0) - 2.0 * 17.0));
        let row = fit.split(true, &[leaf, stack]);
        assert_eq!(row, (2.0 * (8.0 + 1.0) - 8.4, 32.0_f32.max(stack.1)));
    }

    #[test]
    fn tmux_layout_weights_follow_the_fit() {
        let layout = parse_layout("129a,80x24,0,0[80x11,0,0,1,80x12,0,12,2]").unwrap();
        let fit = FITS[0];
        let shape = shape_of(&layout, Some(&fit), &mut |pane| pane);
        let Shape::Split { axis, ratios, .. } = shape else {
            panic!("not a split");
        };
        assert_eq!(axis, Axis::Vertical);
        assert_eq!(ratios, vec![11.0 * 17.0 + 33.0, 12.0 * 17.0 + 33.0]);
        let raw = shape_of(&layout, None, &mut |pane| pane);
        let Shape::Split { ratios, .. } = raw else {
            panic!("not a split");
        };
        assert_eq!(ratios, vec![11.0, 12.0]);
    }
}
