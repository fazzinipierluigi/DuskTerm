//! The system stats bar: CPU, memory, disk and network of the machine the focused tab runs on,
//! on any side of the window. Local samples come from `dt-mod-stats`; an SSH tab's server is
//! sampled through one exec channel on its connection, open only while that tab has the focus
//! and the bar shows. Settings in `[module_settings.stats]`: `side`, `interval_s` and `items`,
//! an ordered list of `{ metric = "cpu" | "ram" | "disk" | "net" }` tables (`show`, a list of
//! metric names, is read when `items` is missing).

use std::collections::VecDeque;
use std::time::Duration;

use dt_core::i18n::tr;
use dt_mod_stats::{Snapshot, Stats};
use gpui::{
    AnyElement, Context, EntityId, IntoElement, ParentElement, Styled, Task, Window, div, px, rgb,
};

use crate::connection_bar::ConnKind;
use crate::pane::TerminalPane;
use crate::workspace::Workspace;

/// Samples kept per source for graphs; only while the bar shows.
const HISTORY: usize = 60;
/// Thickness of a top or bottom bar, and width of a side bar.
const BAR_HEIGHT: f32 = 22.0;
const BAR_WIDTH: f32 = 104.0;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    pub(crate) const fn vertical(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }

    const fn name(self) -> &'static str {
        match self {
            Self::Top => "top",
            Self::Bottom => "bottom",
            Self::Left => "left",
            Self::Right => "right",
        }
    }
}

/// What one bar item measures.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Metric {
    Cpu,
    Ram,
    Disk,
    Net,
}

impl Metric {
    pub(crate) const ALL: [Self; 4] = [Self::Cpu, Self::Ram, Self::Disk, Self::Net];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Cpu => "cpu",
            Self::Ram => "ram",
            Self::Disk => "disk",
            Self::Net => "net",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|metric| metric.key() == key)
    }
}

/// One entry of the bar, in the order the user chose. Later keys (style, color) go here.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) struct Item {
    pub(crate) metric: Metric,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BarSettings {
    pub(crate) side: Side,
    pub(crate) interval_s: u32,
    pub(crate) items: Vec<Item>,
}

impl BarSettings {
    pub(crate) const DEFAULT_INTERVAL_S: u32 = 2;

    /// Reads `[module_settings.stats]`; anything missing or malformed takes its default, and
    /// the interval is kept within 1 to 60 seconds.
    pub(crate) fn from_table(table: Option<&toml::Table>) -> Self {
        let side = match table
            .and_then(|t| t.get("side"))
            .and_then(toml::Value::as_str)
        {
            Some("top") => Side::Top,
            Some("left") => Side::Left,
            Some("right") => Side::Right,
            _ => Side::Bottom,
        };
        let interval_s = table
            .and_then(|t| t.get("interval_s"))
            .and_then(toml::Value::as_integer)
            .map_or(Self::DEFAULT_INTERVAL_S, |value| {
                u32::try_from(value.clamp(1, 60)).unwrap_or(Self::DEFAULT_INTERVAL_S)
            });
        Self {
            side,
            interval_s,
            items: table.map_or_else(default_items, read_items),
        }
    }

    /// Whether the bar lists `metric`.
    #[cfg(test)]
    pub(crate) fn shows(&self, metric: Metric) -> bool {
        self.items.iter().any(|item| item.metric == metric)
    }
}

fn default_items() -> Vec<Item> {
    Metric::ALL
        .into_iter()
        .map(|metric| Item { metric })
        .collect()
}

/// `items` as tables, else the `show` list of names; duplicates and unknown metrics are skipped.
fn read_items(table: &toml::Table) -> Vec<Item> {
    let names: Vec<&str> = if let Some(items) = table.get("items").and_then(toml::Value::as_array) {
        items
            .iter()
            .filter_map(|item| item.as_table()?.get("metric")?.as_str())
            .collect()
    } else if let Some(show) = table.get("show").and_then(toml::Value::as_array) {
        show.iter().filter_map(toml::Value::as_str).collect()
    } else {
        return default_items();
    };
    let mut items: Vec<Item> = Vec::new();
    for metric in names.into_iter().filter_map(Metric::from_key) {
        if !items.iter().any(|item| item.metric == metric) {
            items.push(Item { metric });
        }
    }
    items
}

/// Turns `metric` on or off in the config's item list, keeping the order of the others; a
/// metric turned on goes last.
pub(crate) fn set_shown(config: &mut dt_config::Config, metric: Metric, on: bool) {
    let mut items = BarSettings::from_table(config.module_settings.get(dt_mod_stats::ID)).items;
    items.retain(|item| item.metric != metric);
    if on {
        items.push(Item { metric });
    }
    let list = items
        .iter()
        .map(|item| {
            let mut table = toml::Table::new();
            table.insert("metric".to_owned(), item.metric.key().into());
            toml::Value::Table(table)
        })
        .collect();
    let table = config
        .module_settings
        .entry(dt_mod_stats::ID.to_owned())
        .or_default();
    table.remove("show");
    table.insert("items".to_owned(), toml::Value::Array(list));
}

/// Whether the config lists `metric` on the bar.
pub(crate) fn shown(config: &dt_config::Config, metric: Metric) -> bool {
    BarSettings::from_table(config.module_settings.get(dt_mod_stats::ID))
        .items
        .iter()
        .any(|item| item.metric == metric)
}

/// A byte rate in decimal units: one decimal below 10, none above.
pub(crate) fn rate(bytes_per_s: u64) -> String {
    const UNITS: [&str; 4] = ["kB/s", "MB/s", "GB/s", "TB/s"];
    if bytes_per_s < 1000 {
        return format!("{bytes_per_s} B/s");
    }
    #[expect(clippy::cast_precision_loss, reason = "a rate shown with one decimal")]
    let mut value = bytes_per_s as f64 / 1000.0;
    let mut unit = 0;
    while value >= 999.5 && unit + 1 < UNITS.len() {
        value /= 1000.0;
        unit += 1;
    }
    if value < 9.95 {
        format!("{value:.1} {}", UNITS[unit])
    } else {
        format!("{value:.0} {}", UNITS[unit])
    }
}

fn percent(value: f32) -> String {
    format!("{value:.0}%")
}

/// The text of one bar item.
pub(crate) fn item_text(item: Item, stats: &Stats) -> String {
    match item.metric {
        Metric::Cpu => format!("CPU {}", percent(stats.cpu_percent)),
        Metric::Ram => format!("RAM {}", percent(stats.mem_used_percent)),
        Metric::Disk => format!("{} {}", tr("Disk"), percent(stats.disk_used_percent)),
        Metric::Net => format!("↓ {} ↑ {}", rate(stats.rx_per_s), rate(stats.tx_per_s)),
    }
}

/// The default bar on one line: every metric, in the default order. The bar itself draws each
/// configured item through [`item_text`].
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "the default layout, kept as its reference")
)]
pub(crate) fn format_stats(stats: &Stats) -> String {
    default_items()
        .into_iter()
        .map(|item| item_text(item, stats))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// Where a pane's numbers come from, without the session handle.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum SourceKind {
    Local,
    Remote,
    Unavailable,
}

/// A local shell is this machine; an SSH tab is its server while connected; Telnet and serial
/// lines have no machine the bar can ask.
pub(crate) const fn source_kind(connection: Option<ConnKind>, ssh_live: bool) -> SourceKind {
    match connection {
        None => SourceKind::Local,
        Some(ConnKind::Ssh) if ssh_live => SourceKind::Remote,
        Some(_) => SourceKind::Unavailable,
    }
}

/// Where the focused pane's numbers come from.
pub(crate) enum Source {
    Local,
    /// The focused pane's SSH session, the one the exec channel opens on.
    #[cfg(feature = "ssh")]
    Remote(std::sync::Arc<dt_mod_ssh::SshSession>),
    Unavailable,
}

pub(crate) fn source_for(pane: &TerminalPane) -> Source {
    let connection = pane.connection().map(|connection| connection.kind);
    #[cfg(feature = "ssh")]
    let session = pane.ssh_session();
    #[cfg(not(feature = "ssh"))]
    let session: Option<()> = None;
    match (source_kind(connection, session.is_some()), session) {
        (SourceKind::Local, _) => Source::Local,
        #[cfg(feature = "ssh")]
        (SourceKind::Remote, Some(session)) => Source::Remote(session),
        _ => Source::Unavailable,
    }
}

/// The source the bar shows: the focused pane and its session, so a reconnect or a focus
/// change starts over while the same source never retries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SourceKey {
    pane: Option<EntityId>,
    session: usize,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum View {
    Waiting,
    Values(Stats),
    NotAvailable,
}

/// The bar's state while the module is on. Nothing samples while it is hidden.
#[derive(Default)]
pub(crate) struct StatsBar {
    settings: Option<BarSettings>,
    hidden: bool,
    key: Option<SourceKey>,
    label: Option<String>,
    view: Option<View>,
    last: Option<Snapshot>,
    /// Recent values of the current source, oldest first, for graphs.
    history: VecDeque<Stats>,
    timer: Option<Task<()>>,
    #[cfg(feature = "ssh")]
    remote: Option<remote::Link>,
}

impl StatsBar {
    /// Stops sampling and forgets the source; the next sync starts over.
    fn stop(&mut self) {
        self.timer = None;
        #[cfg(feature = "ssh")]
        {
            self.remote = None;
        }
        self.key = None;
        self.last = None;
        self.view = None;
        self.history = VecDeque::new();
    }

    /// Takes a new snapshot. Returns whether the shown text changed, so an unchanged bar costs
    /// no frame.
    fn push(&mut self, snapshot: Snapshot) -> bool {
        let Some(before) = self.last.replace(snapshot) else {
            return false;
        };
        let stats = dt_mod_stats::rates(&before, &snapshot);
        if self.history.len() == HISTORY {
            self.history.pop_front();
        }
        self.history.push_back(stats);
        let shown = self.text_lines();
        self.view = Some(View::Values(stats));
        self.text_lines() != shown
    }

    fn fail(&mut self) {
        self.timer = None;
        #[cfg(feature = "ssh")]
        {
            self.remote = None;
        }
        self.last = None;
        self.view = Some(View::NotAvailable);
    }

    fn text_lines(&self) -> Vec<String> {
        let items = self
            .settings
            .as_ref()
            .map_or_else(default_items, |settings| settings.items.clone());
        match self.view {
            Some(View::Values(stats)) => {
                items.iter().map(|item| item_text(*item, &stats)).collect()
            }
            Some(View::NotAvailable) => vec![tr("Not available").to_owned()],
            _ => vec!["…".to_owned()],
        }
    }

    /// Records the bar for the flows; nothing without the hook.
    fn dump(&self) {
        let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_STATS") else {
            return;
        };
        let side = self.settings.as_ref().map_or("bottom", |s| s.side.name());
        let source = match (&self.label, self.view) {
            (_, None) => "none".to_owned(),
            (Some(label), _) => format!("remote {label}"),
            (None, _) => "local".to_owned(),
        };
        let state = match self.view {
            Some(View::Values(_)) => "values",
            Some(View::NotAvailable) => "not-available",
            _ => "waiting",
        };
        let text = format!(
            "side={side}\nsource={source}\nstate={state}\nhidden={}\ntext={}\n",
            self.hidden,
            self.text_lines().join(" · ")
        );
        let _ = std::fs::write(path, text);
    }
}

impl Workspace {
    /// Starts, keeps or stops sampling to match the module, the bar's visibility and the
    /// focused pane. Called on every render; it does nothing while the source is unchanged.
    pub(crate) fn sync_stats(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.module_enabled(dt_mod_stats::ID) {
            if self.stats.take().is_some() {
                crate::test_hooks::var("DUSKTERM_TEST_STATS")
                    .map(|path| std::fs::write(path, "off\n"));
            }
            return;
        }
        let settings = BarSettings::from_table(self.config.module_settings.get(dt_mod_stats::ID));
        let (key, source, label) = match self.active_pane() {
            Some(pane) => {
                let id = pane.entity_id();
                let pane = pane.read(cx);
                let source = source_for(pane);
                let session = match &source {
                    #[cfg(feature = "ssh")]
                    Source::Remote(session) => std::sync::Arc::as_ptr(session) as usize,
                    _ => 0,
                };
                let label = pane.connection().map(|c| c.label.clone());
                (
                    SourceKey {
                        pane: Some(id),
                        session,
                    },
                    source,
                    label,
                )
            }
            None => (
                SourceKey {
                    pane: None,
                    session: 0,
                },
                Source::Local,
                None,
            ),
        };
        let bar = self.stats.get_or_insert_with(StatsBar::default);
        if bar.settings.as_ref() != Some(&settings) {
            bar.stop();
            bar.settings = Some(settings.clone());
        }
        if bar.hidden {
            if bar.key.is_some() || bar.view.is_some() {
                bar.stop();
                bar.dump();
            }
            return;
        }
        if bar.key == Some(key) {
            return;
        }
        bar.stop();
        bar.key = Some(key);
        bar.label = label;
        bar.view = Some(View::Waiting);
        let interval = Duration::from_secs(u64::from(settings.interval_s));
        match source {
            Source::Local => {
                bar.timer = Some(cx.spawn_in(window, async move |this, cx| {
                    loop {
                        let go_on = this.update_in(cx, Self::sample_local).unwrap_or(false);
                        if !go_on {
                            break;
                        }
                        cx.background_executor().timer(interval).await;
                    }
                }));
            }
            #[cfg(feature = "ssh")]
            Source::Remote(session) => {
                bar.remote = remote::start(session, settings.interval_s, window, cx);
                if bar.remote.is_none() {
                    bar.view = Some(View::NotAvailable);
                }
            }
            Source::Unavailable => bar.view = Some(View::NotAvailable),
        }
        bar.dump();
    }

    /// One local sample. Skipped while the window is minimized; an error stops the timer
    /// until the focus changes.
    fn sample_local(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if window.is_minimized() {
            return true;
        }
        let Some(bar) = self.stats.as_mut() else {
            return false;
        };
        match dt_mod_stats::local_snapshot() {
            Ok(snapshot) => {
                if bar.push(snapshot) {
                    bar.dump();
                    cx.notify();
                }
                true
            }
            Err(error) => {
                tracing::debug!(%error, "local stats unavailable");
                bar.fail();
                bar.dump();
                cx.notify();
                false
            }
        }
    }

    pub(crate) fn toggle_stats(&mut self, cx: &mut Context<Self>) {
        if let Some(bar) = self.stats.as_mut() {
            bar.hidden = !bar.hidden;
            bar.dump();
            cx.notify();
        }
    }

    /// The bar's side, while it shows.
    pub(crate) fn stats_side(&self) -> Option<Side> {
        let bar = self.stats.as_ref().filter(|bar| !bar.hidden)?;
        Some(bar.settings.as_ref()?.side)
    }

    /// The bar on `content`'s side, so it sits between the content and a tab bar on the same
    /// side and never under the window controls.
    pub(crate) fn wrap_with_stats(&self, content: AnyElement) -> AnyElement {
        let Some(side) = self.stats_side() else {
            return content;
        };
        let Some(bar) = self.stats.as_ref() else {
            return content;
        };
        let theme = self.theme;
        let lines = bar.text_lines();
        let mut strip = div()
            .flex()
            .flex_none()
            .overflow_hidden()
            .bg(crate::chrome::surface(theme.chrome, &theme))
            .text_color(rgb(theme.chrome_text))
            .text_size(px(12.0));
        let label = bar.label.clone();
        if side.vertical() {
            strip = strip
                .flex_col()
                .w(px(BAR_WIDTH))
                .h_full()
                .px(px(8.0))
                .py(px(6.0))
                .gap(px(4.0))
                .children(label.map(|label| div().text_color(rgb(theme.foreground)).child(label)))
                .children(
                    lines
                        .into_iter()
                        .map(|line| div().whitespace_nowrap().child(line)),
                );
        } else {
            strip = strip
                .flex_row()
                .items_center()
                .h(px(BAR_HEIGHT))
                .w_full()
                .px(px(10.0))
                .gap(px(14.0))
                .children(label.map(|label| div().text_color(rgb(theme.foreground)).child(label)))
                .children(
                    lines
                        .into_iter()
                        .map(|line| div().whitespace_nowrap().child(line)),
                );
        }
        let wrapper = div().flex().flex_1().min_w_0().min_h_0();
        let wrapper = if side.vertical() {
            wrapper.flex_row()
        } else {
            wrapper.flex_col()
        };
        match side {
            Side::Top | Side::Left => wrapper.child(strip).child(content),
            Side::Bottom | Side::Right => wrapper.child(content).child(strip),
        }
        .into_any_element()
    }
}

/// Remote samples: one thread per open channel, alive only while the bar shows an SSH tab.
#[cfg(feature = "ssh")]
mod remote {
    use std::sync::Arc;
    use std::time::Duration;

    use dt_mod_ssh::SshSession;
    use dt_mod_stats::{RemoteReader, Snapshot, StatsError};
    use futures::StreamExt as _;
    use gpui::{Context, Task, Window};

    use super::View;
    use crate::workspace::Workspace;

    pub(super) enum Event {
        Sample(Snapshot),
        Failed,
    }

    /// Dropping it closes the channel: the thread sees the stop and drops the stream inside
    /// its runtime, which sends the channel close.
    pub(crate) struct Link {
        _stop: tokio::sync::oneshot::Sender<()>,
        _task: Task<()>,
    }

    /// How long a sample may take: the first one or the next one.
    fn patience(interval_s: u32) -> Duration {
        Duration::from_secs(u64::from(interval_s) * 3 + 10)
    }

    pub(super) fn start(
        session: Arc<SshSession>,
        interval_s: u32,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Link> {
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let (events, mut received) = futures::channel::mpsc::unbounded();
        std::thread::Builder::new()
            .name("dt-stats-ssh".to_owned())
            .spawn(move || run(session, interval_s, stopped, &events))
            .map_err(|error| tracing::warn!(%error, "could not start the stats reader"))
            .ok()?;
        let patience = patience(interval_s);
        let task = cx.spawn_in(window, async move |this, cx| {
            loop {
                let timer = cx.background_executor().timer(patience);
                let event = futures::select_biased! {
                    event = received.next() => event.unwrap_or(Event::Failed),
                    () = futures::FutureExt::fuse(timer) => Event::Failed,
                };
                let failed = matches!(event, Event::Failed);
                let go_on = this
                    .update_in(cx, |this, window, cx| this.remote_event(&event, window, cx))
                    .unwrap_or(false);
                if failed || !go_on {
                    break;
                }
            }
        });
        Some(Link {
            _stop: stop,
            _task: task,
        })
    }

    impl Workspace {
        fn remote_event(
            &mut self,
            event: &Event,
            window: &mut Window,
            cx: &mut Context<Self>,
        ) -> bool {
            let Some(bar) = self.stats.as_mut() else {
                return false;
            };
            match event {
                Event::Sample(snapshot) => {
                    let minimized = window.is_minimized();
                    if bar.push(*snapshot) && !minimized {
                        bar.dump();
                        cx.notify();
                    }
                    true
                }
                Event::Failed => {
                    // Shown until the focus moves: the same source is not retried.
                    if bar.view != Some(View::NotAvailable) {
                        bar.fail();
                        bar.dump();
                        cx.notify();
                    }
                    false
                }
            }
        }
    }

    /// Opens the exec channel and reads samples until the stop, an end of stream, a non-Linux
    /// server or a sample that does not come in time. Any end but the stop reports `Failed`.
    fn run(
        session: Arc<SshSession>,
        interval_s: u32,
        mut stopped: tokio::sync::oneshot::Receiver<()>,
        events: &futures::channel::mpsc::UnboundedSender<Event>,
    ) {
        use tokio::io::AsyncReadExt as _;

        let failed = || {
            let _ = events.unbounded_send(Event::Failed);
        };
        // The runtime comes first: the stream must be dropped inside it.
        let Ok(runtime) = tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
        else {
            failed();
            return;
        };
        let opened = session.exec(&dt_mod_stats::remote_command(interval_s));
        // The channel does not need the session handle: closing the tab ends the connection.
        drop(session);
        let stream = match opened {
            Ok(stream) => stream,
            Err(error) => {
                tracing::debug!(%error, "stats exec refused");
                failed();
                return;
            }
        };
        let patience = super::remote::patience(interval_s);
        runtime.block_on(async move {
            let mut stream = stream;
            let mut reader = RemoteReader::new();
            let mut chunk = vec![0u8; 8192];
            let mut deadline = tokio::time::Instant::now() + patience;
            'read: loop {
                tokio::select! {
                    _ = &mut stopped => break 'read,
                    read = tokio::time::timeout_at(deadline, stream.read(&mut chunk)) => {
                        let n = match read {
                            Ok(Ok(n)) if n > 0 => n,
                            Ok(_) => {
                                if reader.finish().is_some() {
                                    failed();
                                }
                                break 'read;
                            }
                            Err(_) => {
                                failed();
                                break 'read;
                            }
                        };
                        for sample in reader.feed(&chunk[..n]) {
                            match sample {
                                Ok(snapshot) => {
                                    deadline = tokio::time::Instant::now() + patience;
                                    let _ = events.unbounded_send(Event::Sample(snapshot));
                                }
                                Err(StatsError::NotLinux) => {
                                    failed();
                                    break 'read;
                                }
                                // One bad sample is skipped; only lasting silence fails.
                                Err(error) => tracing::debug!(%error, "remote stats sample"),
                            }
                        }
                    }
                }
            }
            drop(stream);
            // The close message is sent by a task the drop spawned on this runtime.
            for _ in 0..4 {
                tokio::task::yield_now().await;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::connection_bar::ConnKind;
    use dt_mod_stats::Stats;

    #[test]
    fn format_is_compact() {
        let stats = Stats {
            cpu_percent: 12.4,
            mem_used_percent: 40.6,
            disk_used_percent: 63.0,
            rx_per_s: 1_234_567,
            tx_per_s: 20_400,
        };
        assert_eq!(
            format_stats(&stats),
            "CPU 12% · RAM 41% · Disk 63% · ↓ 1.2 MB/s ↑ 20 kB/s"
        );
        assert_eq!(rate(0), "0 B/s");
        assert_eq!(rate(999), "999 B/s");
        assert_eq!(rate(9_960), "10 kB/s");
        assert_eq!(rate(3_400_000_000), "3.4 GB/s");
    }

    #[test]
    fn source_follows_focus() {
        assert_eq!(source_kind(None, false), SourceKind::Local);
        assert_eq!(source_kind(Some(ConnKind::Ssh), true), SourceKind::Remote);
        // An SSH tab whose connection is closed has no machine to ask.
        assert_eq!(
            source_kind(Some(ConnKind::Ssh), false),
            SourceKind::Unavailable
        );
        assert_eq!(
            source_kind(Some(ConnKind::Telnet), false),
            SourceKind::Unavailable
        );
        assert_eq!(
            source_kind(Some(ConnKind::Serial), false),
            SourceKind::Unavailable
        );
    }

    #[test]
    fn interval_is_clamped() {
        let table = |text: &str| -> toml::Table { text.parse().unwrap() };
        assert_eq!(BarSettings::from_table(None).interval_s, 2);
        assert_eq!(
            BarSettings::from_table(Some(&table("interval_s = 0"))).interval_s,
            1
        );
        assert_eq!(
            BarSettings::from_table(Some(&table("interval_s = 600"))).interval_s,
            60
        );
        assert_eq!(
            BarSettings::from_table(Some(&table("interval_s = 5"))).interval_s,
            5
        );
        assert_eq!(
            BarSettings::from_table(Some(&table("interval_s = \"x\""))).interval_s,
            2
        );
        let s = BarSettings::from_table(Some(&table("side = \"left\"\nshow = [\"net\", \"cpu\"]")));
        assert_eq!(s.side, Side::Left);
        let metrics: Vec<_> = s.items.iter().map(|item| item.metric).collect();
        assert_eq!(metrics, [Metric::Net, Metric::Cpu]);
        let d = BarSettings::from_table(Some(&table("side = \"middle\"")));
        assert_eq!(d.side, Side::Bottom);
        assert!(Metric::ALL.into_iter().all(|metric| d.shows(metric)));
    }

    #[test]
    fn items_keep_their_order_and_extra_keys_are_ignored() {
        let table: toml::Table = "items = [{ metric = \"disk\", style = \"graph\" }, { metric = \"cpu\" }, { metric = \"cpu\" }, { metric = \"gpu\" }]"
            .parse()
            .unwrap();
        let metrics: Vec<_> = BarSettings::from_table(Some(&table))
            .items
            .iter()
            .map(|item| item.metric)
            .collect();
        assert_eq!(metrics, [Metric::Disk, Metric::Cpu]);
        let mut config = dt_config::Config::default();
        set_shown(&mut config, Metric::Ram, false);
        set_shown(&mut config, Metric::Ram, true);
        let metrics: Vec<_> = BarSettings::from_table(config.module_settings.get("stats"))
            .items
            .iter()
            .map(|item| item.metric)
            .collect();
        assert_eq!(
            metrics,
            [Metric::Cpu, Metric::Disk, Metric::Net, Metric::Ram]
        );
        assert!(shown(&config, Metric::Ram));
    }
}
