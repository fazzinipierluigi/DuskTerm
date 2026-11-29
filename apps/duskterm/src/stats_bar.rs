//! The system stats bar: CPU, load, memory, disk, network, uptime, processes, temperature and
//! battery of the machine the focused tab runs on, on any side of the window. Local samples come
//! from `dt-mod-stats`; an SSH tab's server is sampled through one exec channel on its
//! connection, open only while that tab has the focus and the bar shows. Only the sources the
//! listed items need are read.
//!
//! Settings in `[module_settings.stats]`: `side`, `interval_s` and `items`, an ordered list of
//! `{ metric, style, color, label }` tables: `style` is `number`, `sparkline`, `gauge` or
//! `number+sparkline`, `color` is `"#RRGGBB"` or `"auto"` (the accent), `label` replaces the
//! metric's short name. Missing keys take their defaults, so Task 18's `{ metric = ... }` items
//! and the older `show` list of names load unchanged.
//!
//! The bar and the editor's preview draw items with the same functions, [`strip`] and
//! [`render_item`], so they cannot differ.

use std::collections::VecDeque;
use std::time::Duration;

use dt_core::i18n::tr;
use dt_core::theme::Theme;
pub(crate) use dt_mod_stats::Metric;
use dt_mod_stats::{Needs, Snapshot, Stats};
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, Bounds, Context, Div, Hsla, IntoElement, ParentElement, Pixels, Styled, Task,
    Window, canvas, div, fill, point, px, rgb, size,
};

use crate::connection_bar::ConnKind;
use crate::pane::TerminalPane;
use crate::workspace::Workspace;

/// Samples kept per source for graphs; only while the bar shows.
pub(crate) const HISTORY: usize = 60;
/// Thickness of a top or bottom bar, and width of a side bar.
const BAR_HEIGHT: f32 = 22.0;
const BAR_WIDTH: f32 = 104.0;
/// A sparkline: one whole-pixel column per sample, at most [`HISTORY`] of them.
const SPARK_WIDTH: f32 = 60.0;
const SPARK_HEIGHT: f32 = 14.0;
const GAUGE_WIDTH: f32 = 40.0;
const GAUGE_HEIGHT: f32 = 6.0;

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

/// How one item draws its metric.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Style {
    Number,
    Sparkline,
    Gauge,
    NumberSparkline,
}

impl Style {
    pub(crate) const ALL: [Self; 4] = [
        Self::Number,
        Self::Sparkline,
        Self::Gauge,
        Self::NumberSparkline,
    ];

    pub(crate) const fn key(self) -> &'static str {
        match self {
            Self::Number => "number",
            Self::Sparkline => "sparkline",
            Self::Gauge => "gauge",
            Self::NumberSparkline => "number+sparkline",
        }
    }

    /// The name in the editor, before translation.
    pub(crate) const fn title(self) -> &'static str {
        match self {
            Self::Number => "Number",
            Self::Sparkline => "Graph",
            Self::Gauge => "Gauge",
            Self::NumberSparkline => "Number and graph",
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|style| style.key() == key)
    }
}

/// An item's color: the accent, or one the user picked.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ItemColor {
    Auto,
    Rgb(u32),
}

impl ItemColor {
    fn key(self) -> String {
        match self {
            Self::Auto => "auto".to_owned(),
            Self::Rgb(color) => crate::color_picker::format_hex(color),
        }
    }

    fn from_key(key: &str) -> Option<Self> {
        if key == "auto" {
            Some(Self::Auto)
        } else {
            crate::color_picker::parse_hex(key).map(Self::Rgb)
        }
    }
}

/// One entry of the bar, in the order the user chose.
#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct Item {
    pub(crate) metric: Metric,
    pub(crate) style: Style,
    pub(crate) color: ItemColor,
    /// Replaces the metric's short name; never blank.
    pub(crate) label: Option<String>,
}

impl Item {
    /// The metric as a number, in the accent color, with its short name.
    pub(crate) const fn new(metric: Metric) -> Self {
        Self {
            metric,
            style: Style::Number,
            color: ItemColor::Auto,
            label: None,
        }
    }

    fn from_table(table: &toml::Table) -> Option<Self> {
        let text = |key: &str| table.get(key).and_then(toml::Value::as_str);
        let label = text("label")
            .map(str::trim)
            .filter(|label| !label.is_empty())
            .map(str::to_owned);
        Some(Self {
            metric: Metric::from_key(text("metric")?)?,
            style: text("style")
                .and_then(Style::from_key)
                .unwrap_or(Style::Number),
            color: text("color")
                .and_then(ItemColor::from_key)
                .unwrap_or(ItemColor::Auto),
            label,
        })
    }

    fn to_table(&self) -> toml::Table {
        let mut table = toml::Table::new();
        table.insert("metric".to_owned(), self.metric.key().into());
        table.insert("style".to_owned(), self.style.key().into());
        table.insert("color".to_owned(), self.color.key().into());
        if let Some(label) = &self.label {
            table.insert("label".to_owned(), label.as_str().into());
        }
        table
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BarSettings {
    pub(crate) side: Side,
    pub(crate) interval_s: u32,
    pub(crate) items: Vec<Item>,
    /// "Show stats bar": saved, so a hidden bar stays hidden after a restart.
    pub(crate) visible: bool,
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
            visible: table
                .and_then(|t| t.get("visible"))
                .and_then(toml::Value::as_bool)
                .unwrap_or(true),
        }
    }

    /// The sources the listed items need: nothing else is read.
    pub(crate) fn needs(&self) -> Needs {
        Needs::of(self.items.iter().map(|item| item.metric))
    }

    /// Whether the bar lists `metric`.
    #[cfg(test)]
    pub(crate) fn shows(&self, metric: Metric) -> bool {
        self.items.iter().any(|item| item.metric == metric)
    }
}

/// Task 18's bar: CPU, memory, disk and network as numbers.
pub(crate) fn default_items() -> Vec<Item> {
    [Metric::Cpu, Metric::Ram, Metric::Disk, Metric::Net]
        .into_iter()
        .map(Item::new)
        .collect()
}

/// `items` as tables, else the `show` list of names; duplicates and unknown metrics are skipped.
fn read_items(table: &toml::Table) -> Vec<Item> {
    let read: Vec<Item> = if let Some(items) = table.get("items").and_then(toml::Value::as_array) {
        items
            .iter()
            .filter_map(|item| Item::from_table(item.as_table()?))
            .collect()
    } else if let Some(show) = table.get("show").and_then(toml::Value::as_array) {
        show.iter()
            .filter_map(toml::Value::as_str)
            .filter_map(Metric::from_key)
            .map(Item::new)
            .collect()
    } else {
        return default_items();
    };
    let mut items: Vec<Item> = Vec::with_capacity(read.len());
    for item in read {
        if !items.iter().any(|kept| kept.metric == item.metric) {
            items.push(item);
        }
    }
    items
}

/// Saves `items` as the bar's list, in order; the old `show` list goes.
pub(crate) fn write_items(config: &mut dt_config::Config, items: &[Item]) {
    let list = items
        .iter()
        .map(|item| toml::Value::Table(item.to_table()))
        .collect();
    let table = config
        .module_settings
        .entry(dt_mod_stats::ID.to_owned())
        .or_default();
    table.remove("show");
    table.insert("items".to_owned(), toml::Value::Array(list));
}

/// Whether the bar shows, from the saved "Show stats bar" switch.
pub(crate) fn visible(config: &dt_config::Config) -> bool {
    BarSettings::from_table(config.module_settings.get(dt_mod_stats::ID)).visible
}

/// Flips the saved "Show stats bar" switch.
pub(crate) fn toggle_visible(config: &mut dt_config::Config) {
    let on = visible(config);
    crate::settings_model::set_module_value(
        config,
        dt_mod_stats::ID,
        "visible",
        toml::Value::Boolean(!on),
    );
}

/// The metric's name in the editor's palette, before translation.
pub(crate) const fn metric_title(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "CPU",
        Metric::CpuPerCore => "CPU cores",
        Metric::Load1 => "Load",
        Metric::Load5 => "Load (5 min)",
        Metric::Load15 => "Load (15 min)",
        Metric::Ram => "Memory",
        Metric::Swap => "Swap",
        Metric::Disk => "Disk",
        Metric::DiskRead => "Disk read",
        Metric::DiskWrite => "Disk write",
        Metric::Net => "Network",
        Metric::NetRx => "Download speed",
        Metric::NetTx => "Upload speed",
        Metric::Uptime => "Uptime",
        Metric::Processes => "Processes",
        Metric::Temperature => "Temperature",
        Metric::Battery => "Battery",
        Metric::HarnessTokens => "Harness tokens",
        Metric::HarnessCost => "Harness cost",
        Metric::HarnessSessionTime => "Harness session time",
        Metric::ProcessCpu => "Process CPU",
        Metric::ProcessRam => "Process memory",
        Metric::ProcessNet => "Process network",
    }
}

/// The short name before an item's value, before translation; empty for the arrows of the
/// network items.
const fn short_label(metric: Metric) -> &'static str {
    match metric {
        Metric::Cpu => "CPU",
        Metric::CpuPerCore => "Cores",
        Metric::Load1 => "Load",
        Metric::Load5 => "Load 5",
        Metric::Load15 => "Load 15",
        Metric::Ram => "RAM",
        Metric::Swap => "Swap",
        Metric::Disk => "Disk",
        Metric::DiskRead => "Read",
        Metric::DiskWrite => "Write",
        Metric::Net => "",
        Metric::NetRx => "↓",
        Metric::NetTx => "↑",
        Metric::Uptime => "Uptime",
        Metric::Processes => "Procs",
        Metric::Temperature => "Temp",
        Metric::Battery => "Battery",
        Metric::HarnessTokens => "Tokens",
        Metric::HarnessCost => "Cost",
        Metric::HarnessSessionTime => "Session",
        Metric::ProcessCpu => "Proc CPU",
        Metric::ProcessRam => "Proc RAM",
        Metric::ProcessNet => "Proc net",
    }
}

/// The name an item shows before its value or graph.
pub(crate) fn item_label(item: &Item) -> String {
    item.label
        .clone()
        .unwrap_or_else(|| tr(short_label(item.metric)).to_owned())
}

/// A byte rate in decimal units: one decimal below 10, none above.
pub(crate) fn rate(bytes_per_s: u64) -> String {
    dt_mod_stats::format_rate(bytes_per_s)
}

/// The value part of an item: `12%`, `↓ 1.2 MB/s ↑ 20 kB/s`, or "Not available".
fn value_text(metric: Metric, stats: &Stats) -> String {
    if metric == Metric::Net {
        return format!("↓ {} ↑ {}", rate(stats.rx_per_s), rate(stats.tx_per_s));
    }
    dt_mod_stats::value(stats, metric).map_or_else(
        || tr("Not available").to_owned(),
        |value| dt_mod_stats::format_value(metric, value),
    )
}

/// The text of one bar item: its name and its value.
pub(crate) fn item_text(item: &Item, stats: &Stats) -> String {
    let label = item_label(item);
    let value = value_text(item.metric, stats);
    if label.is_empty() {
        value
    } else {
        format!("{label} {value}")
    }
}

/// The default bar on one line: every metric, in the default order. The bar itself draws each
/// configured item through [`render_item`].
#[cfg_attr(
    not(test),
    allow(dead_code, reason = "the default layout, kept as its reference")
)]
pub(crate) fn format_stats(stats: &Stats) -> String {
    default_items()
        .iter()
        .map(|item| item_text(item, stats))
        .collect::<Vec<_>>()
        .join(" · ")
}

/// What an item draws, from its style.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct Parts {
    pub(crate) number: bool,
    pub(crate) graph: bool,
    pub(crate) gauge: bool,
}

pub(crate) const fn parts(item: &Item) -> Parts {
    match item.style {
        Style::Number => Parts {
            number: true,
            graph: false,
            gauge: false,
        },
        Style::Sparkline => Parts {
            number: false,
            graph: true,
            gauge: false,
        },
        Style::Gauge => Parts {
            number: false,
            graph: false,
            gauge: true,
        },
        Style::NumberSparkline => Parts {
            number: true,
            graph: true,
            gauge: false,
        },
    }
}

/// Column heights of a sparkline, oldest first, kept inline: drawing one allocates nothing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Spark {
    len: usize,
    heights: [f32; HISTORY],
}

impl Spark {
    pub(crate) fn heights(&self) -> &[f32] {
        &self.heights[..self.len]
    }
}

/// Scales the last [`HISTORY`] samples to `height`: `full` is the value that fills it, or the
/// largest sample when the metric has no fixed scale. NaN and negative samples are 0; any
/// other nonzero sample is at least one pixel.
pub(crate) fn sparkline_heights(samples: &[f64], full: Option<f64>, height: f32) -> Spark {
    let samples = &samples[samples.len().saturating_sub(HISTORY)..];
    let clean = |v: f64| if v.is_finite() && v > 0.0 { v } else { 0.0 };
    let top = full.unwrap_or_else(|| samples.iter().copied().map(clean).fold(0.0, f64::max));
    let mut spark = Spark {
        len: samples.len(),
        heights: [0.0; HISTORY],
    };
    if top > 0.0 {
        for (slot, sample) in spark.heights.iter_mut().zip(samples) {
            #[expect(clippy::cast_possible_truncation, reason = "a height in pixels")]
            let h = ((clean(*sample) / top).min(1.0) * f64::from(height)) as f32;
            // A nonzero sample is at least one pixel tall, so a quiet machine still shows.
            *slot = if clean(*sample) > 0.0 {
                h.max(1.0)
            } else {
                0.0
            };
        }
    }
    spark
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

/// The machine the bar shows. Every local pane is the same machine, so switching between local
/// tabs keeps the samples and their history; an SSH or other connected pane is its own source,
/// per pane and session, so a reconnect starts over while the same source never retries.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct SourceKey {
    pane: Option<u64>,
    session: usize,
}

fn source_key(kind: SourceKind, pane: Option<u64>, session: usize) -> SourceKey {
    match kind {
        SourceKind::Local => SourceKey {
            pane: None,
            session: 0,
        },
        SourceKind::Remote | SourceKind::Unavailable => SourceKey { pane, session },
    }
}

/// Whether sampling starts over: a new source, or a failed one after the focus moved.
fn needs_restart(
    current: Option<SourceKey>,
    failed: bool,
    focus_moved: bool,
    next: SourceKey,
) -> bool {
    current != Some(next) || (failed && focus_moved)
}

#[derive(Clone, Copy, Debug, PartialEq)]
#[allow(
    clippy::large_enum_variant,
    reason = "one per bar; `Stats` is `Copy` and kept inline as in the history"
)]
pub(crate) enum View {
    Waiting,
    Values(Stats),
    NotAvailable,
}

/// What the bar shows: the state, the remote's name and the recent values for graphs. The
/// editor's preview gets a copy, so it draws the same numbers.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct BarData {
    pub(crate) view: Option<View>,
    pub(crate) label: Option<String>,
    /// Recent values of the current source, oldest first.
    history: VecDeque<Stats>,
}

impl BarData {
    /// The preview of a source that failed still shows the items, waiting.
    pub(crate) fn for_preview(&self) -> Self {
        let mut data = self.clone();
        if data.view != Some(View::NotAvailable) && data.view.is_some() {
            return data;
        }
        data.view = Some(View::Waiting);
        data
    }
}

/// The focused pane's AI harness session figures, laid over each sample.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct HarnessFigures {
    pub(crate) tokens: Option<u64>,
    pub(crate) cost_usd: Option<f64>,
    pub(crate) session_s: Option<u64>,
}

impl HarnessFigures {
    fn lay_over(self, stats: &mut Stats) {
        stats.harness_tokens = self.tokens;
        #[expect(clippy::cast_possible_truncation, reason = "a shown cost")]
        let cost = self.cost_usd.map(|cost| cost as f32);
        stats.harness_cost_usd = cost;
        stats.harness_session_s = self.session_s.map(|s| u32::try_from(s).unwrap_or(u32::MAX));
    }
}

/// The bar's state while the module is on. Nothing samples while it is hidden.
#[derive(Default)]
pub(crate) struct StatsBar {
    /// The focused pane's harness figures, set before each sample is pushed.
    harness: HarnessFigures,
    settings: Option<BarSettings>,
    key: Option<SourceKey>,
    /// The focused pane, so a failed local source retries when the focus moves.
    focused: Option<u64>,
    data: BarData,
    last: Option<Snapshot>,
    timer: Option<Task<()>>,
    /// Counts changes to what the bar shows, so the settings preview gets each one once.
    generation: u64,
    /// The settings view and the generation it was last given.
    shared: Option<(gpui::EntityId, u64)>,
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
        self.data.view = None;
        self.data.history = VecDeque::new();
        self.generation += 1;
    }

    fn items(&self) -> &[Item] {
        self.settings.as_ref().map_or(&[], |s| s.items.as_slice())
    }

    /// Takes a new snapshot. Returns whether the bar changed, so an unchanged bar costs no
    /// frame: a graph changes with every sample, numbers only when their text does.
    fn push(&mut self, snapshot: Snapshot) -> bool {
        let Some(before) = self.last.replace(snapshot) else {
            return false;
        };
        let Some(after) = self.last.as_ref() else {
            return false;
        };
        let mut stats = dt_mod_stats::rates(&before, after);
        self.harness.lay_over(&mut stats);
        if self.data.history.len() == HISTORY {
            self.data.history.pop_front();
        }
        self.data.history.push_back(stats);
        let shown = self.text_lines();
        self.data.view = Some(View::Values(stats));
        let graphs = self.items().iter().any(|item| {
            let parts = parts(item);
            parts.graph || parts.gauge
        });
        let changed = graphs || self.text_lines() != shown;
        if changed {
            self.generation += 1;
        }
        changed
    }

    fn fail(&mut self) {
        self.timer = None;
        #[cfg(feature = "ssh")]
        {
            self.remote = None;
        }
        self.last = None;
        self.data.view = Some(View::NotAvailable);
        self.generation += 1;
    }

    fn text_lines(&self) -> Vec<String> {
        match self.data.view {
            Some(View::Values(stats)) => self
                .items()
                .iter()
                .map(|item| item_text(item, &stats))
                .collect(),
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
        let source = match (&self.data.label, self.data.view) {
            (_, None) => "none".to_owned(),
            (Some(label), _) => format!("remote {label}"),
            (None, _) => "local".to_owned(),
        };
        let state = match self.data.view {
            Some(View::Values(_)) => "values",
            Some(View::NotAvailable) => "not-available",
            _ => "waiting",
        };
        let items: Vec<String> = self
            .items()
            .iter()
            .map(|item| {
                format!(
                    "{}:{}:{}",
                    item.metric.key(),
                    item.style.key(),
                    item.color.key()
                )
            })
            .collect();
        let text = format!(
            "side={side}\nsource={source}\nstate={state}\nhidden={}\nitems={}\nhistory={}\ntext={}\n",
            !self.settings.as_ref().is_none_or(|s| s.visible),
            items.join(","),
            self.data.history.len(),
            self.text_lines().join(" · ")
        );
        let _ = std::fs::write(path, text);
    }
}

/// Whether new settings need the sampling to start over: a new interval, the bar shown or
/// hidden, or, for a server, other sources to read (the script is told them when it starts).
/// Order, style, color and label changes keep the samples and their history.
fn settings_restart(old: Option<&BarSettings>, new: &BarSettings, remote: bool) -> bool {
    old.is_none_or(|old| {
        old.interval_s != new.interval_s
            || old.visible != new.visible
            || (remote && old.needs() != new.needs())
    })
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
        self.sync_stats_source(window, cx);
        self.share_stats(cx);
    }

    #[allow(clippy::too_many_lines, reason = "one linear choice of the source")]
    fn sync_stats_source(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let settings = BarSettings::from_table(self.config.module_settings.get(dt_mod_stats::ID));
        let (focused, key, source, label) = match self.active_pane() {
            Some(pane) => {
                let id = pane.entity_id().as_u64();
                let pane = pane.read(cx);
                let source = source_for(pane);
                let (kind, session) = match &source {
                    Source::Local => (SourceKind::Local, 0),
                    #[cfg(feature = "ssh")]
                    Source::Remote(session) => {
                        (SourceKind::Remote, std::sync::Arc::as_ptr(session) as usize)
                    }
                    Source::Unavailable => (SourceKind::Unavailable, 0),
                };
                let label = pane.connection().map(|c| c.label.clone());
                (Some(id), source_key(kind, Some(id), session), source, label)
            }
            None => (
                None,
                source_key(SourceKind::Local, None, 0),
                Source::Local,
                None,
            ),
        };
        let bar = self.stats.get_or_insert_with(StatsBar::default);
        if bar.settings.as_ref() != Some(&settings) {
            #[cfg(feature = "ssh")]
            let remote = bar.remote.is_some();
            #[cfg(not(feature = "ssh"))]
            let remote = false;
            if settings_restart(bar.settings.as_ref(), &settings, remote) {
                bar.stop();
            }
            bar.settings = Some(settings.clone());
            bar.generation += 1;
            bar.dump();
        }
        if !settings.visible {
            if bar.key.is_some() || bar.data.view.is_some() {
                bar.stop();
                bar.dump();
            }
            return;
        }
        let focus_moved = bar.focused != focused;
        bar.focused = focused;
        let failed = bar.data.view == Some(View::NotAvailable);
        if !needs_restart(bar.key, failed, focus_moved, key) {
            return;
        }
        bar.stop();
        bar.key = Some(key);
        bar.data.label = label;
        bar.data.view = Some(View::Waiting);
        let interval = Duration::from_secs(u64::from(settings.interval_s));
        match source {
            Source::Local => {
                bar.timer = Some(cx.spawn_in(window, async move |this, cx| {
                    loop {
                        // Win32 and `/proc` reads can take milliseconds: never on the UI thread.
                        // The items are read each time, so a new item is sampled from the next
                        // tick on and an unused source is never read.
                        let Ok((minimized, needs, pid)) = this.update_in(cx, |this, window, cx| {
                            let needs = this.stats_needs();
                            let pid = needs
                                .process()
                                .then(|| this.active_pane())
                                .flatten()
                                .and_then(|pane| pane.read(cx).child_pid());
                            (window.is_minimized(), needs, pid)
                        }) else {
                            break;
                        };
                        if !minimized && !needs.is_empty() {
                            let sample = cx
                                .background_executor()
                                .spawn(async move {
                                    dt_mod_stats::local_sample(needs).map(|mut snapshot| {
                                        snapshot.process =
                                            pid.and_then(dt_mod_stats::process_sample);
                                        snapshot
                                    })
                                })
                                .await;
                            let go_on = this
                                .update(cx, |this, cx| this.apply_local(sample, cx))
                                .unwrap_or(false);
                            if !go_on {
                                break;
                            }
                        }
                        cx.background_executor().timer(interval).await;
                    }
                }));
            }
            #[cfg(feature = "ssh")]
            Source::Remote(session) => {
                bar.remote =
                    remote::start(session, settings.interval_s, settings.needs(), window, cx);
                if bar.remote.is_none() {
                    bar.data.view = Some(View::NotAvailable);
                }
            }
            Source::Unavailable => bar.data.view = Some(View::NotAvailable),
        }
        bar.dump();
    }

    /// The focused pane's harness figures for the bar; none without the harness module.
    #[allow(clippy::unused_self, reason = "the harness module may be built out")]
    fn stats_harness(&self) -> HarnessFigures {
        #[cfg(feature = "harness")]
        if let Some(figures) = self.harness_figures() {
            return HarnessFigures {
                tokens: figures.tokens,
                cost_usd: figures.cost_usd,
                session_s: figures.session_s,
            };
        }
        HarnessFigures::default()
    }

    /// A harness event changed the figures: the bar shows them now, not at the next sample.
    #[cfg(feature = "harness")]
    pub(crate) fn refresh_stats_harness(&mut self, cx: &mut Context<Self>) {
        let harness = self.stats_harness();
        let Some(bar) = self.stats.as_mut() else {
            return;
        };
        if bar.harness == harness {
            return;
        }
        bar.harness = harness;
        if let Some(View::Values(stats)) = bar.data.view.as_mut() {
            harness.lay_over(stats);
            if let Some(last) = bar.data.history.back_mut() {
                harness.lay_over(last);
            }
            bar.generation += 1;
            bar.dump();
            self.share_stats(cx);
            cx.notify();
        }
    }

    fn stats_needs(&self) -> Needs {
        self.stats
            .as_ref()
            .and_then(|bar| bar.settings.as_ref())
            .map_or(Needs::default(), BarSettings::needs)
    }

    /// Gives the settings preview what the bar shows, once per change.
    fn share_stats(&mut self, cx: &mut Context<Self>) {
        let (Some(bar), Some((settings, _))) = (self.stats.as_mut(), self.settings.as_ref()) else {
            return;
        };
        let now = (settings.entity_id(), bar.generation);
        if bar.shared == Some(now) {
            return;
        }
        bar.shared = Some(now);
        let data = bar.data.clone();
        settings.update(cx, |settings, cx| settings.set_stats_data(data, cx));
    }

    /// Applies one local sample, taken off the UI thread. An error stops the timer until the
    /// focus moves.
    fn apply_local(
        &mut self,
        sample: Result<Snapshot, dt_mod_stats::StatsError>,
        cx: &mut Context<Self>,
    ) -> bool {
        let harness = self.stats_harness();
        let Some(bar) = self.stats.as_mut() else {
            return false;
        };
        bar.harness = harness;
        match sample {
            Ok(snapshot) => {
                if bar.push(snapshot) {
                    bar.dump();
                    // Shared here, outside a frame, so the preview repaints with the bar.
                    self.share_stats(cx);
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

    /// The palette's show or hide: flips the saved "Show stats bar" switch.
    pub(crate) fn toggle_stats(&mut self, cx: &mut Context<Self>) {
        let mut config = self.config.clone();
        toggle_visible(&mut config);
        self.commit_config(config, cx);
    }

    /// The bar's side, while it shows.
    pub(crate) fn stats_side(&self) -> Option<Side> {
        let settings = self.stats.as_ref()?.settings.as_ref()?;
        settings.visible.then_some(settings.side)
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
        let failed = bar.data.view == Some(View::NotAvailable);
        let items = if failed { &[][..] } else { bar.items() };
        let strip = bar_contents(strip(side, &theme), &bar.data, side, &theme).children(
            items
                .iter()
                .enumerate()
                .map(|(index, item)| render_item(item, index, "bar", &bar.data, side, &theme)),
        );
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

/// The empty bar on `side`: the bar and the editor's preview both start from it.
pub(crate) fn strip(side: Side, theme: &Theme) -> Div {
    let strip = div()
        .flex()
        .flex_none()
        .overflow_hidden()
        .bg(crate::chrome::surface(theme.chrome, theme))
        .text_color(rgb(theme.chrome_text))
        // Set here, not inherited: the settings page uses another font, and the preview must
        // draw exactly what the bar draws.
        .font_family(crate::ui_font::family())
        .text_size(px(12.0))
        .line_height(px(16.0));
    if side.vertical() {
        strip
            .flex_col()
            .w(px(BAR_WIDTH))
            .h_full()
            .px(px(8.0))
            .py(px(6.0))
            .gap(px(4.0))
            .children(crate::layout_probe::probe("stats-strip", 8.0))
    } else {
        // Items that do not fit on the bar wrap to a second line, which the bar hides: an item
        // is shown whole or not at all, never cut at the edge.
        strip
            .flex_row()
            .flex_wrap()
            .items_center()
            .h(px(BAR_HEIGHT))
            .w_full()
            .px(px(10.0))
            .gap(px(14.0))
            .children(crate::layout_probe::probe("stats-strip", 10.0))
    }
}

/// The server's name first, and "Not available" in place of the items when the source failed.
pub(crate) fn bar_contents(strip: Div, data: &BarData, side: Side, theme: &Theme) -> Div {
    strip
        .children(data.label.clone().map(|label| {
            div()
                .text_color(rgb(theme.foreground))
                .min_w_0()
                .max_w_full()
                .when(!side.vertical(), |label| {
                    label.h(px(BAR_HEIGHT)).flex().items_center()
                })
                .child(div().min_w_0().truncate().child(label))
        }))
        .children(
            (data.view == Some(View::NotAvailable))
                .then(|| div().whitespace_nowrap().child(tr("Not available"))),
        )
}

/// One item as the bar draws it. `place` and `index` name it for the flows' layout dump.
pub(crate) fn render_item(
    item: &Item,
    index: usize,
    place: &'static str,
    data: &BarData,
    side: Side,
    theme: &Theme,
) -> Div {
    let stats = match data.view {
        Some(View::Values(stats)) => Some(stats),
        _ => None,
    };
    let parts = parts(item);
    let (text_color, graph_color) = match item.color {
        ItemColor::Auto => (theme.chrome_text, theme.accent),
        ItemColor::Rgb(color) => (color, color),
    };
    let mut label = item_label(item);
    if label.is_empty() && !parts.number {
        tr(metric_title(item.metric)).clone_into(&mut label);
    }
    let text = if parts.number {
        let value = stats.map_or_else(|| "…".to_owned(), |s| value_text(item.metric, &s));
        if label.is_empty() {
            value
        } else {
            format!("{label} {value}")
        }
    } else {
        label
    };
    let mut element = div()
        .flex()
        .flex_none()
        .whitespace_nowrap()
        .text_color(rgb(text_color));
    element = if side.vertical() {
        element.flex_col().gap(px(2.0))
    } else {
        // A full-height line each, so an item that wraps lands below the bar, hidden.
        element
            .flex_row()
            .items_center()
            .h(px(BAR_HEIGHT))
            .gap(px(4.0))
    };
    if side.vertical() && parts.number && item.metric == Metric::Net {
        // A side bar is narrow: download and upload on their own lines.
        let lines = stats.map_or_else(
            || ["↓ …".to_owned(), "↑ …".to_owned()],
            |s| {
                [
                    format!("↓ {}", rate(s.rx_per_s)),
                    format!("↑ {}", rate(s.tx_per_s)),
                ]
            },
        );
        let label = item_label(item);
        element = element
            .children((!label.is_empty()).then(|| div().child(label)))
            .children(lines.into_iter().map(|line| div().child(line)));
    } else {
        element = element.child(text);
    }
    if parts.graph {
        element = element.child(sparkline(item.metric, &data.history, graph_color, theme));
    }
    if parts.gauge {
        element = element.child(gauge(item.metric, stats, &data.history, graph_color, theme));
    }
    element.children(layout_probe(|| format!("{place}:{index}")))
}

/// A faint track behind graphs, so an empty one still shows its place.
fn track(theme: &Theme) -> Hsla {
    Hsla::from(rgb(theme.chrome_text)).opacity(0.15)
}

/// Up to [`HISTORY`] one-pixel columns, newest on the right: at most 61 quads.
fn sparkline(metric: Metric, history: &VecDeque<Stats>, color: u32, theme: &Theme) -> AnyElement {
    let mut samples = [0f64; HISTORY];
    let mut len = 0;
    for (slot, stats) in samples.iter_mut().zip(history) {
        *slot = dt_mod_stats::value(stats, metric).unwrap_or(0.0);
        len += 1;
    }
    let spark = sparkline_heights(&samples[..len], metric.full_scale(), SPARK_HEIGHT);
    let back = track(theme);
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            window.paint_quad(fill(bounds, back));
            let heights = spark.heights();
            // Whole-pixel columns from a whole-pixel origin: crisp, and the same wherever the
            // item sits.
            let left = f32::from(bounds.origin.x).round();
            let bottom = (f32::from(bounds.origin.y) + f32::from(bounds.size.height)).round();
            let first = HISTORY - heights.len();
            for (i, height) in heights.iter().enumerate() {
                if *height <= 0.0 {
                    continue;
                }
                let height = height.round().max(1.0);
                #[expect(clippy::cast_precision_loss, reason = "at most 60 columns")]
                let x = left + (first + i) as f32;
                window.paint_quad(fill(
                    Bounds::new(point(px(x), px(bottom - height)), size(px(1.0), px(height))),
                    rgb(color),
                ));
            }
        },
    )
    .flex_none()
    .w(px(SPARK_WIDTH))
    .h(px(SPARK_HEIGHT))
    .into_any_element()
}

/// A bar filled to the value: of its full scale, else of the largest recent value. CPU cores
/// draw one column per core.
fn gauge(
    metric: Metric,
    stats: Option<Stats>,
    history: &VecDeque<Stats>,
    color: u32,
    theme: &Theme,
) -> AnyElement {
    let back = track(theme);
    if metric == Metric::CpuPerCore {
        let cores = stats.map_or_else(Default::default, |s| s.cores);
        #[expect(clippy::cast_precision_loss, reason = "at most 64 cores")]
        let width = (cores.percents().len().max(1) as f32 * 4.0).min(SPARK_WIDTH);
        return canvas(
            |_, _, _| (),
            move |bounds: Bounds<Pixels>, (), window, _| {
                window.paint_quad(fill(bounds, back));
                let percents = cores.percents();
                #[expect(clippy::cast_precision_loss, reason = "at most 64 cores")]
                let column = f32::from(bounds.size.width) / percents.len().max(1) as f32;
                for (i, pct) in percents.iter().enumerate() {
                    let height = f32::from(bounds.size.height) * f32::from(*pct) / 100.0;
                    #[expect(clippy::cast_precision_loss, reason = "at most 64 cores")]
                    let x = column * i as f32;
                    let origin = point(
                        bounds.origin.x + px(x),
                        bounds.origin.y + bounds.size.height - px(height),
                    );
                    window.paint_quad(fill(
                        Bounds::new(origin, size(px((column - 1.0).max(1.0)), px(height))),
                        rgb(color),
                    ));
                }
            },
        )
        .flex_none()
        .w(px(width))
        .h(px(SPARK_HEIGHT))
        .into_any_element();
    }
    let value = stats
        .and_then(|s| dt_mod_stats::value(&s, metric))
        .unwrap_or(0.0);
    let full = metric.full_scale().unwrap_or_else(|| {
        history
            .iter()
            .filter_map(|s| dt_mod_stats::value(s, metric))
            .fold(0.0, f64::max)
    });
    #[expect(
        clippy::cast_possible_truncation,
        reason = "a fraction of a few pixels"
    )]
    let fraction = if full > 0.0 && value.is_finite() {
        (value / full).clamp(0.0, 1.0) as f32
    } else {
        0.0
    };
    canvas(
        |_, _, _| (),
        move |bounds: Bounds<Pixels>, (), window, _| {
            window.paint_quad(fill(bounds, back));
            let filled = size(bounds.size.width * fraction, bounds.size.height);
            window.paint_quad(fill(Bounds::new(bounds.origin, filled), rgb(color)));
        },
    )
    .flex_none()
    .w(px(GAUGE_WIDTH))
    .h(px(GAUGE_HEIGHT))
    .into_any_element()
}

/// Records an element's bounds as `name x y width height` in `DUSKTERM_TEST_STATS_LAYOUT`, for
/// the flows' clicks, drags and pixel checks; nothing without the hook.
pub(crate) fn layout_probe(name: impl FnOnce() -> String) -> Option<AnyElement> {
    static PATH: std::sync::OnceLock<Option<std::path::PathBuf>> = std::sync::OnceLock::new();
    PATH.get_or_init(|| crate::test_hooks::var("DUSKTERM_TEST_STATS_LAYOUT").map(Into::into))
        .as_ref()?;
    let name = name();
    Some(
        canvas(
            move |bounds, _, _| record_layout(&name, bounds),
            |_, (), _, _| (),
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element(),
    )
}

fn record_layout(name: &str, bounds: Bounds<Pixels>) {
    static LINES: std::sync::Mutex<std::collections::BTreeMap<String, String>> =
        std::sync::Mutex::new(std::collections::BTreeMap::new());
    let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_STATS_LAYOUT") else {
        return;
    };
    let line = format!(
        "{} {} {} {}",
        f32::from(bounds.origin.x),
        f32::from(bounds.origin.y),
        f32::from(bounds.size.width),
        f32::from(bounds.size.height)
    );
    let Ok(mut lines) = LINES.lock() else {
        return;
    };
    if lines.get(name) == Some(&line) {
        return;
    }
    lines.insert(name.to_owned(), line);
    let mut text = String::new();
    for (name, value) in lines.iter() {
        text.push_str(name);
        text.push(' ');
        text.push_str(value);
        text.push('\n');
    }
    let _ = std::fs::write(path, text);
}

/// Remote samples: one thread per open channel, alive only while the bar shows an SSH tab.
#[cfg(feature = "ssh")]
mod remote {
    use std::sync::Arc;
    use std::time::Duration;

    use dt_mod_ssh::SshSession;
    use dt_mod_stats::{Needs, RemoteReader, Snapshot, StatsError};
    use futures::StreamExt as _;
    use gpui::{Context, Task, Window};

    use super::View;
    use crate::workspace::Workspace;

    pub(super) enum Event {
        Sample(Box<Snapshot>),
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
        needs: Needs,
        window: &mut Window,
        cx: &mut Context<Workspace>,
    ) -> Option<Link> {
        let (stop, stopped) = tokio::sync::oneshot::channel();
        let (events, mut received) = futures::channel::mpsc::unbounded();
        std::thread::Builder::new()
            .name("dt-stats-ssh".to_owned())
            .spawn(move || run(session, interval_s, needs, stopped, &events))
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
            let harness = self.stats_harness();
            let Some(bar) = self.stats.as_mut() else {
                return false;
            };
            bar.harness = harness;
            match event {
                Event::Sample(snapshot) => {
                    let minimized = window.is_minimized();
                    if bar.push((**snapshot).clone()) && !minimized {
                        bar.dump();
                        self.share_stats(cx);
                        cx.notify();
                    }
                    true
                }
                Event::Failed => {
                    // Shown until the focus moves: the same source is not retried.
                    if bar.data.view != Some(View::NotAvailable) {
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
        needs: Needs,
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
        let opened = session.exec(&dt_mod_stats::remote_command_with(interval_s, needs));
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
                                    let _ = events.unbounded_send(Event::Sample(Box::new(snapshot)));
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
            crate::ssh_exec::close(stream).await;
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
            ..Stats::default()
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
        assert!(
            [Metric::Cpu, Metric::Ram, Metric::Disk, Metric::Net]
                .into_iter()
                .all(|metric| d.shows(metric))
        );
    }

    #[test]
    fn local_tabs_share_one_source() {
        // Two local panes are the same machine: switching between them keeps the samples.
        let a = source_key(SourceKind::Local, Some(7), 0);
        let b = source_key(SourceKind::Local, Some(9), 0);
        assert_eq!(a, b);
        assert!(!needs_restart(Some(a), false, true, b));
        // After a local failure, a focus change tries again; the same focus does not.
        assert!(needs_restart(Some(a), true, true, b));
        assert!(!needs_restart(Some(a), true, false, b));
        // An SSH tab is its own source, per pane and session.
        let remote = source_key(SourceKind::Remote, Some(7), 42);
        assert_ne!(remote, a);
        assert!(needs_restart(Some(a), false, false, remote));
        assert_ne!(remote, source_key(SourceKind::Remote, Some(7), 43));
        assert!(needs_restart(None, false, false, a));
    }

    #[test]
    fn visibility_is_saved() {
        let mut config = dt_config::Config::default();
        assert!(BarSettings::from_table(config.module_settings.get("stats")).visible);
        toggle_visible(&mut config);
        assert!(!BarSettings::from_table(config.module_settings.get("stats")).visible);
        assert!(!visible(&config));
        toggle_visible(&mut config);
        assert!(visible(&config));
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
        let mut items = BarSettings::from_table(None).items;
        items.retain(|item| item.metric != Metric::Ram);
        items.push(Item::new(Metric::Ram));
        write_items(&mut config, &items);
        let metrics: Vec<_> = BarSettings::from_table(config.module_settings.get("stats"))
            .items
            .iter()
            .map(|item| item.metric)
            .collect();
        assert_eq!(
            metrics,
            [Metric::Cpu, Metric::Disk, Metric::Net, Metric::Ram]
        );
    }

    #[test]
    fn items_round_trip_and_old_config_loads() {
        let table = |text: &str| -> toml::Table { text.parse().unwrap() };
        // Task 18's shape: metric only, and the older `show` list.
        let old = BarSettings::from_table(Some(&table(
            "items = [{ metric = \"net\" }, { metric = \"cpu\" }]",
        )));
        assert_eq!(old.items, [Item::new(Metric::Net), Item::new(Metric::Cpu)]);
        let show = BarSettings::from_table(Some(&table("show = [\"disk\"]")));
        assert_eq!(show.items, [Item::new(Metric::Disk)]);
        // Every key, written and read back.
        let items = vec![
            Item {
                metric: Metric::Cpu,
                style: Style::NumberSparkline,
                color: ItemColor::Rgb(0x00e5_534b),
                label: Some("Processor".to_owned()),
            },
            Item {
                style: Style::Gauge,
                ..Item::new(Metric::Load1)
            },
            Item::new(Metric::Temperature),
        ];
        let mut config = dt_config::Config::default();
        write_items(&mut config, &items);
        let text = toml::to_string(&config.module_settings).unwrap();
        assert!(text.contains("style = \"number+sparkline\""), "{text}");
        assert!(text.contains("color = \"#e5534b\""), "{text}");
        assert!(text.contains("color = \"auto\""), "{text}");
        let back = BarSettings::from_table(config.module_settings.get("stats")).items;
        assert_eq!(back, items);
        // Bad values take their defaults; unknown metrics and duplicates are skipped.
        let bad = BarSettings::from_table(Some(&table(
            "items = [{ metric = \"cpu\", style = \"pie\", color = \"red\", label = 3 }, { metric = \"gpu\" }, { metric = \"cpu\" }]",
        )));
        assert_eq!(bad.items, [Item::new(Metric::Cpu)]);
        // The bar asks only for what it shows.
        assert_eq!(
            BarSettings::from_table(Some(&table("items = [{ metric = \"load5\" }]"))).needs(),
            dt_mod_stats::Needs::of([Metric::Load5])
        );
    }

    #[test]
    fn sparkline_points_scale_to_height() {
        let spark = sparkline_heights(&[0.0, 50.0, 100.0, 150.0], Some(100.0), 14.0);
        assert_eq!(spark.heights(), &[0.0, 7.0, 14.0, 14.0]);
        // Without a full scale the largest sample fills the height.
        let spark = sparkline_heights(&[1.0, 2.0, 4.0], None, 10.0);
        assert_eq!(spark.heights(), &[2.5, 5.0, 10.0]);
        // A small nonzero value still shows: one pixel at least; zero stays empty.
        let spark = sparkline_heights(&[0.0, 2.0, 100.0], Some(100.0), 14.0);
        assert_eq!(spark.heights(), &[0.0, 1.0, 14.0]);
        // All zero, NaN or negative: flat, never outside the bar.
        let spark = sparkline_heights(&[0.0, f64::NAN, -3.0], None, 10.0);
        assert!(spark.heights().iter().all(|h| (0.0..=10.0).contains(h)));
        // At most one point per kept sample.
        let many: Vec<f64> = (0..200).map(f64::from).collect();
        assert_eq!(
            sparkline_heights(&many, None, 10.0).heights().len(),
            HISTORY
        );
        assert!(
            (sparkline_heights(&many, None, 10.0).heights()[HISTORY - 1] - 10.0).abs()
                < f32::EPSILON
        );
    }
}
