//! The stats bar editor on the System stats settings page: a live preview of the bar on its
//! side, drawn by the bar's own [`render_item`], a palette of the metrics not shown yet, and the
//! selected item's style, color, label and Remove. Metrics are dragged from the palette into
//! the preview, items dragged to reorder and out to the palette to remove; every change is
//! emitted at once, so the page saves it and the real bar follows.
//!
//! Keyboard, once the editor has it (Enter on "Bar items", or a click): Tab and Shift+Tab move
//! through the items and the palette, arrows move the item, Enter edits it (or adds a palette
//! metric), Delete removes it, Escape gives the keyboard back. While editing: Left and Right
//! change the style, C opens the color picker, A goes back to the accent, L edits the label.

use dt_core::i18n::tr;
use dt_core::theme::Theme;
use gpui::{
    AppContext, Context, Div, Entity, EventEmitter, FocusHandle, Hsla, InteractiveElement,
    IntoElement, KeyDownEvent, ParentElement, Render, SharedString, Stateful,
    StatefulInteractiveElement, Styled, Subscription, Window, div, prelude::FluentBuilder, px, rgb,
};

use crate::color_picker::{ColorPicker, ColorPickerEvent};
use crate::stats_bar::{
    BarData, Item, ItemColor, Metric, Side, Style, bar_contents, default_items, layout_probe,
    metric_title, render_item, strip,
};
use crate::text_field::{TextField, TextFieldEvent};

/// The editor's list: the items in order and the one being edited. Pure, so the moves are
/// tested without a window.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct Model {
    items: Vec<Item>,
    selected: Option<usize>,
}

impl Model {
    pub(crate) const fn new(items: Vec<Item>) -> Self {
        Self {
            items,
            selected: None,
        }
    }

    pub(crate) fn items(&self) -> &[Item] {
        &self.items
    }

    pub(crate) const fn selected(&self) -> Option<usize> {
        self.selected
    }

    pub(crate) fn select(&mut self, index: Option<usize>) {
        self.selected = index.filter(|i| *i < self.items.len());
    }

    /// Moves an item to `to`, the others closing up; the selection follows it.
    pub(crate) fn move_item(&mut self, from: usize, to: usize) {
        if from >= self.items.len() {
            return;
        }
        let to = to.min(self.items.len() - 1);
        let item = self.items.remove(from);
        self.items.insert(to, item);
        if self.selected == Some(from) {
            self.selected = Some(to);
        }
    }

    /// Moves the selected item one place earlier or later, never past the ends. Returns
    /// whether it moved.
    pub(crate) fn step_selected(&mut self, delta: i32) -> bool {
        let Some(from) = self.selected else {
            return false;
        };
        let to = if delta < 0 {
            from.saturating_sub(1)
        } else {
            from + 1
        };
        if to == from || to >= self.items.len() {
            return false;
        }
        self.move_item(from, to);
        true
    }

    /// Adds `metric` at `at` (the end when past it), selected. A metric already shown moves
    /// there instead: the bar lists each metric once.
    pub(crate) fn insert(&mut self, metric: Metric, at: usize) {
        if let Some(from) = self.items.iter().position(|item| item.metric == metric) {
            self.move_item(from, at);
            self.selected = Some(at.min(self.items.len() - 1));
            return;
        }
        let at = at.min(self.items.len());
        self.items.insert(at, Item::new(metric));
        self.selected = Some(at);
    }

    pub(crate) fn remove(&mut self, index: usize) {
        if index >= self.items.len() {
            return;
        }
        self.items.remove(index);
        // The neighbour takes the selection, so the keyboard can go on.
        self.selected = (!self.items.is_empty()).then(|| index.min(self.items.len() - 1));
    }

    pub(crate) fn set_style(&mut self, index: usize, style: Style) {
        if let Some(item) = self.items.get_mut(index) {
            item.style = style;
        }
    }

    /// The next or the previous style, round.
    pub(crate) fn cycle_style(&mut self, index: usize, delta: i32) {
        let Some(item) = self.items.get(index) else {
            return;
        };
        let count = Style::ALL.len();
        let at = Style::ALL
            .iter()
            .position(|style| *style == item.style)
            .unwrap_or(0);
        let next = if delta < 0 {
            (at + count - 1) % count
        } else {
            (at + 1) % count
        };
        self.set_style(index, Style::ALL[next]);
    }

    /// Returns whether the color changed.
    pub(crate) fn set_color(&mut self, index: usize, color: ItemColor) -> bool {
        match self.items.get_mut(index) {
            Some(item) if item.color != color => {
                item.color = color;
                true
            }
            _ => false,
        }
    }

    /// A blank label goes back to the metric's own name.
    pub(crate) fn set_label(&mut self, index: usize, label: &str) {
        if let Some(item) = self.items.get_mut(index) {
            let label = label.trim();
            item.label = (!label.is_empty()).then(|| label.to_owned());
        }
    }

    /// CPU, memory, disk and network as numbers, as a new bar.
    pub(crate) fn reset(&mut self) {
        self.items = default_items();
        self.selected = None;
    }

    /// The metrics not on the bar, in their usual order.
    pub(crate) fn palette(&self) -> Vec<Metric> {
        Metric::ALL
            .into_iter()
            .filter(|metric| !self.items.iter().any(|item| item.metric == *metric))
            .collect()
    }
}

/// Where the keyboard is in the editor.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
enum Cursor {
    Item(usize),
    Palette(usize),
}

/// The editor's keyboard state: where it is, and whether the item is being edited.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct Keys {
    cursor: Option<Cursor>,
    /// Enter on an item: arrows change its style instead of moving it.
    editing: bool,
}

/// What a key did, for the view to act on.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
struct KeyOutcome {
    /// The key was the editor's: it goes no further.
    handled: bool,
    /// The list changed: save it.
    changed: bool,
    /// The selection moved: the panel shows another item.
    reselected: bool,
    then: Then,
}

/// What the view does after a key, besides saving and showing the selection.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
enum Then {
    #[default]
    Nothing,
    /// Escape: the page takes the keyboard back.
    Leave,
    OpenPicker,
    FocusLabel,
    /// Escape during a drag: the drag ends and nothing is dropped.
    CancelDrag,
}

/// One key in the editor, without a window, so the whole state machine is tested.
fn handle_key(
    model: &mut Model,
    keys: &mut Keys,
    key: &str,
    shift: bool,
    dragging: bool,
) -> KeyOutcome {
    let mut out = KeyOutcome {
        handled: true,
        ..KeyOutcome::default()
    };
    if dragging {
        out.handled = key == "escape";
        if out.handled {
            out.then = Then::CancelDrag;
        }
        return out;
    }
    let follow = |model: &Model, keys: &mut Keys| {
        keys.cursor = model.selected().map(Cursor::Item);
        if keys.cursor.is_none() {
            keys.editing = false;
        }
    };
    match (key, keys.editing, keys.cursor) {
        ("tab", _, _) => {
            step_cursor(model, keys, shift);
            out.reselected = true;
        }
        ("escape", true, _) => keys.editing = false,
        ("escape", false, _) => {
            *keys = Keys::default();
            model.select(None);
            out.reselected = true;
            out.then = Then::Leave;
        }
        ("delete" | "backspace", _, Some(Cursor::Item(index))) => {
            model.remove(index);
            follow(model, keys);
            out.changed = true;
            out.reselected = true;
        }
        ("enter" | "space", false, Some(Cursor::Palette(index))) => {
            if let Some(metric) = model.palette().get(index).copied() {
                model.insert(metric, usize::MAX);
                follow(model, keys);
                out.changed = true;
                out.reselected = true;
            }
        }
        ("enter" | "space", editing, Some(Cursor::Item(_))) if model.selected().is_some() => {
            keys.editing = !editing;
        }
        ("left" | "up" | "right" | "down", false, Some(Cursor::Item(_))) => {
            let delta = if matches!(key, "left" | "up") { -1 } else { 1 };
            out.changed = model.step_selected(delta);
            follow(model, keys);
        }
        ("left" | "right" | "up" | "down", true, _) => {
            if let Some(index) = model.selected() {
                let delta = if matches!(key, "left" | "up") { -1 } else { 1 };
                model.cycle_style(index, delta);
                out.changed = true;
            }
        }
        ("c", true, _) => out.then = Then::OpenPicker,
        ("a", true, _) => {
            out.changed = model
                .selected()
                .is_some_and(|index| model.set_color(index, ItemColor::Auto));
        }
        ("l", true, _) => out.then = Then::FocusLabel,
        _ => out.handled = false,
    }
    out
}

/// Tab order: the items, then the palette.
fn step_cursor(model: &mut Model, keys: &mut Keys, back: bool) {
    let items = model.items().len();
    let total = items + model.palette().len();
    keys.editing = false;
    if total == 0 {
        return;
    }
    let at = match keys.cursor {
        Some(Cursor::Item(i)) => i,
        Some(Cursor::Palette(i)) => items + i,
        None if back => 0,
        None => total - 1,
    };
    let next = if back {
        (at + total - 1) % total
    } else {
        (at + 1) % total
    };
    if next < items {
        keys.cursor = Some(Cursor::Item(next));
        model.select(Some(next));
    } else {
        keys.cursor = Some(Cursor::Palette(next - items));
        model.select(None);
    }
}

pub(crate) enum StatsEditorEvent {
    /// The new list, to save.
    Changed(Vec<Item>),
    /// Escape: the page takes the keyboard back.
    Leave,
}

/// An item being dragged in the preview.
#[derive(Clone)]
struct DraggedItem {
    index: usize,
    title: SharedString,
}

/// A palette metric being dragged into the preview.
#[derive(Clone)]
struct DraggedMetric {
    metric: Metric,
    title: SharedString,
}

fn ghost(title: SharedString, theme: Theme) -> impl IntoElement {
    div()
        .px_2()
        .py_1()
        .rounded(px(4.0))
        .bg(rgb(theme.selection_bg))
        .text_color(rgb(theme.selection_fg))
        .text_size(px(12.0))
        .child(title)
}

struct Ghost {
    title: SharedString,
    theme: Theme,
}

impl Render for Ghost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        ghost(self.title.clone(), self.theme)
    }
}

pub(crate) struct StatsEditor {
    model: Model,
    side: Side,
    data: BarData,
    theme: Theme,
    focus: FocusHandle,
    keys: Keys,
    label: Entity<TextField>,
    _label_events: Subscription,
    picker: Option<(Entity<ColorPicker>, Subscription)>,
}

impl EventEmitter<StatsEditorEvent> for StatsEditor {}

impl StatsEditor {
    pub(crate) fn new(
        items: Vec<Item>,
        side: Side,
        data: BarData,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let label = cx.new(|cx| TextField::new("", tr("Label"), theme, cx));
        let label_events = cx.subscribe_in(&label, window, Self::on_label_event);
        Self {
            model: Model::new(items),
            side,
            data,
            theme,
            focus: cx.focus_handle(),
            keys: Keys::default(),
            label,
            _label_events: label_events,
            picker: None,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// Takes the saved list, side and theme; the selection stays while the list is the same.
    pub(crate) fn set_config(
        &mut self,
        items: Vec<Item>,
        side: Side,
        theme: Theme,
        cx: &mut Context<Self>,
    ) {
        if self.model.items != items {
            let selected = self.model.selected;
            self.model = Model::new(items);
            self.model.select(selected);
        }
        self.side = side;
        self.theme = theme;
        cx.notify();
    }

    /// What the bar shows now: the preview draws the same.
    pub(crate) fn set_data(&mut self, data: BarData, cx: &mut Context<Self>) {
        if self.data != data {
            self.data = data;
            cx.notify();
        }
    }

    pub(crate) fn reset(&mut self, cx: &mut Context<Self>) {
        self.model.reset();
        self.after_select(cx);
        self.changed(cx);
    }

    fn changed(&mut self, cx: &mut Context<Self>) {
        self.dump();
        cx.emit(StatsEditorEvent::Changed(self.model.items.clone()));
        cx.notify();
    }

    /// Shows the selected item's label in the field.
    fn after_select(&mut self, cx: &mut Context<Self>) {
        let text = self
            .model
            .selected
            .and_then(|i| self.model.items.get(i))
            .and_then(|item| item.label.clone())
            .unwrap_or_default();
        self.label.update(cx, |field, cx| field.set_text(&text, cx));
        if self.model.selected.is_none() {
            self.keys.editing = false;
            self.picker = None;
        }
    }

    fn select(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus);
        self.model.select(Some(index));
        self.keys.cursor = Some(Cursor::Item(index));
        self.picker = None;
        self.after_select(cx);
        self.dump();
        cx.notify();
    }

    fn move_to(&mut self, from: usize, to: usize, cx: &mut Context<Self>) {
        self.model.move_item(from, to);
        self.model
            .select(Some(to.min(self.model.items.len().saturating_sub(1))));
        self.keys.cursor = self.model.selected.map(Cursor::Item);
        self.after_select(cx);
        self.changed(cx);
    }

    fn insert(&mut self, metric: Metric, at: usize, cx: &mut Context<Self>) {
        self.model.insert(metric, at);
        self.keys.cursor = self.model.selected.map(Cursor::Item);
        self.after_select(cx);
        self.changed(cx);
    }

    fn remove(&mut self, index: usize, cx: &mut Context<Self>) {
        self.model.remove(index);
        self.keys.cursor = self.model.selected.map(Cursor::Item);
        self.after_select(cx);
        self.changed(cx);
    }

    fn set_style(&mut self, style: Style, cx: &mut Context<Self>) {
        if let Some(index) = self.model.selected {
            self.model.set_style(index, style);
            self.changed(cx);
        }
    }

    fn set_color(&mut self, color: ItemColor, cx: &mut Context<Self>) {
        if let Some(index) = self.model.selected
            && self.model.set_color(index, color)
        {
            self.changed(cx);
        }
    }

    /// Opens the picker on the item's color, or on the accent; again closes it.
    fn toggle_picker(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some() {
            window.focus(&self.focus);
            cx.notify();
            return;
        }
        let Some(item) = self.model.selected.and_then(|i| self.model.items.get(i)) else {
            return;
        };
        let initial = match item.color {
            ItemColor::Auto => self.theme.accent,
            ItemColor::Rgb(color) => color,
        };
        let theme = self.theme;
        let picker = cx.new(|cx| ColorPicker::new(initial, theme, window, cx));
        let subscription = cx.subscribe_in(&picker, window, |this, _, event, window, cx| {
            if let ColorPickerEvent::Picked(color) = event {
                this.set_color(ItemColor::Rgb(*color), cx);
            }
            this.picker = None;
            window.focus(&this.focus);
            cx.notify();
        });
        window.focus(&picker.read(cx).focus_handle());
        self.picker = Some((picker, subscription));
        self.dump();
        cx.notify();
    }

    fn on_label_event(
        &mut self,
        field: &Entity<TextField>,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Changed => {
                if let Some(index) = self.model.selected {
                    let text = field.read(cx).text().to_owned();
                    self.model.set_label(index, &text);
                    self.changed(cx);
                }
            }
            TextFieldEvent::Submit | TextFieldEvent::Cancel | TextFieldEvent::Next { .. } => {
                window.focus(&self.focus);
                cx.notify();
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // Keys of the label field and the color picker stay with them.
        if !self.focus.is_focused(window) {
            return;
        }
        let key = event.keystroke.key.as_str();
        let shift = event.keystroke.modifiers.shift;
        let out = handle_key(
            &mut self.model,
            &mut self.keys,
            key,
            shift,
            cx.has_active_drag(),
        );
        if !out.handled {
            return;
        }
        cx.stop_propagation();
        if out.then == Then::CancelDrag {
            cx.stop_active_drag(window);
        }
        if out.reselected {
            self.picker = None;
            self.after_select(cx);
        }
        if out.changed {
            self.changed(cx);
        }
        match out.then {
            Then::Leave => cx.emit(StatsEditorEvent::Leave),
            Then::FocusLabel => window.focus(&self.label.read(cx).focus_handle()),
            Then::OpenPicker => return self.toggle_picker(window, cx),
            Then::Nothing | Then::CancelDrag => {}
        }
        self.dump();
        cx.notify();
    }

    /// Records the editor for the flows: the list, the selection and the mode.
    fn dump(&self) {
        let Some(path) = crate::test_hooks::var("DUSKTERM_TEST_STATS_EDITOR") else {
            return;
        };
        let items: Vec<String> = self
            .model
            .items()
            .iter()
            .map(|item| format!("{}:{}", item.metric.key(), item.style.key()))
            .collect();
        let cursor = match self.keys.cursor {
            Some(Cursor::Item(i)) => format!("item {i}"),
            Some(Cursor::Palette(i)) => format!("palette {i}"),
            None => "none".to_owned(),
        };
        let text = format!(
            "items={}\nselected={}\ncursor={cursor}\nediting={}\npicker={}\n",
            items.join(","),
            self.model
                .selected
                .map_or_else(|| "none".to_owned(), |i| i.to_string()),
            self.keys.editing,
            self.picker.is_some()
        );
        let _ = std::fs::write(path, text);
    }

    fn render_preview(&self, focused: bool, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let side = self.side;
        let data = self.data.for_preview();
        let mut bar = bar_contents(strip(side, &theme), &data, side, &theme);
        for (index, item) in self.model.items.iter().enumerate() {
            let marked = self.model.selected == Some(index)
                || (focused && self.keys.cursor == Some(Cursor::Item(index)));
            let title = SharedString::from(tr(metric_title(item.metric)).to_owned());
            bar = bar.child(
                div()
                    .id(("stats-preview-item", index))
                    .relative()
                    .flex_none()
                    .cursor_pointer()
                    .child(render_item(item, index, "preview", &data, side, &theme))
                    .when(marked, |cell| {
                        cell.child(
                            div()
                                .absolute()
                                .top(px(-3.0))
                                .bottom(px(-3.0))
                                .left(px(-5.0))
                                .right(px(-5.0))
                                .rounded(px(3.0))
                                .border_1()
                                .border_color(rgb(theme.accent)),
                        )
                    })
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.select(index, window, cx)),
                    )
                    .on_drag(DraggedItem { index, title }, move |dragged, _, _, cx| {
                        cx.new(|_| Ghost {
                            title: dragged.title.clone(),
                            theme,
                        })
                    })
                    .on_drop(cx.listener(move |this, dragged: &DraggedItem, _, cx| {
                        this.move_to(dragged.index, index, cx);
                    }))
                    .on_drop(cx.listener(move |this, dragged: &DraggedMetric, _, cx| {
                        this.insert(dragged.metric, index, cx);
                    })),
            );
        }
        // Dropped on the bar but past the items: last.
        let bar = bar
            .id("stats-preview-bar")
            .on_drop(cx.listener(|this, dragged: &DraggedMetric, _, cx| {
                this.insert(dragged.metric, usize::MAX, cx);
            }))
            .on_drop(cx.listener(|this, dragged: &DraggedItem, _, cx| {
                this.move_to(dragged.index, usize::MAX, cx);
            }))
            .children(layout_probe(|| "preview:bar".to_owned()));
        // The bar keeps its own size, wider or taller than the preview when it holds many
        // items, and the preview scrolls so the whole result shows.
        let bar = if side.vertical() {
            div()
                .id("stats-preview-scroll")
                .flex()
                .flex_col()
                .flex_none()
                .h_full()
                .overflow_y_scroll()
                .child(bar.h_auto().min_h_full())
        } else {
            div()
                .id("stats-preview-scroll")
                .flex()
                .flex_row()
                .flex_none()
                .w_full()
                .overflow_x_scroll()
                .child(bar.w_auto().min_w_full())
        };
        // A window in miniature: the bar on its side of a terminal.
        let content = div()
            .flex_1()
            .min_w_0()
            .min_h_0()
            .bg(crate::chrome::surface(theme.background, &theme));
        let window = div()
            .flex()
            .w_full()
            .h(px(if side.vertical() { 170.0 } else { 96.0 }))
            .rounded(px(4.0))
            .border_1()
            .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.2))
            .overflow_hidden()
            // The part of the preview that shows, which does not scroll.
            .children(layout_probe(|| "preview:view".to_owned()));
        let window = if side.vertical() {
            window.flex_row()
        } else {
            window.flex_col()
        };
        match side {
            Side::Top | Side::Left => window.child(bar).child(content),
            Side::Bottom | Side::Right => window.child(content).child(bar),
        }
    }

    fn render_palette(&self, focused: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = self.theme;
        let chips = self
            .model
            .palette()
            .into_iter()
            .enumerate()
            .map(|(index, metric)| {
                let title = SharedString::from(tr(metric_title(metric)).to_owned());
                let marked = focused && self.keys.cursor == Some(Cursor::Palette(index));
                div()
                    .id(("stats-palette", index))
                    .relative()
                    .px_2()
                    .py_1()
                    .rounded(px(4.0))
                    .border_1()
                    .border_color(if marked {
                        rgb(theme.accent).into()
                    } else {
                        Hsla::from(rgb(theme.foreground)).opacity(0.2)
                    })
                    .bg(rgb(theme.chrome))
                    .text_size(px(12.0))
                    .cursor_pointer()
                    .child(title.clone())
                    .children(layout_probe(|| format!("palette:{}", metric.key())))
                    .on_click(cx.listener(move |this, _, window, cx| {
                        window.focus(&this.focus);
                        this.insert(metric, usize::MAX, cx);
                    }))
                    .on_drag(DraggedMetric { metric, title }, move |dragged, _, _, cx| {
                        cx.new(|_| Ghost {
                            title: dragged.title.clone(),
                            theme,
                        })
                    })
            });
        div()
            .id("stats-palette")
            .flex()
            .flex_wrap()
            .gap(px(6.0))
            .min_h(px(30.0))
            .p(px(6.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
            .children(chips)
            // An item dropped back here leaves the bar.
            .on_drop(cx.listener(|this, dragged: &DraggedItem, _, cx| {
                this.remove(dragged.index, cx);
            }))
    }

    fn render_styles(&self, item: &Item, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let styles = Style::ALL
            .into_iter()
            .map(|style| {
                crate::settings_ui::radio_button(
                    ("stats-style", style as usize),
                    tr(style.title()),
                    None,
                    item.style == style,
                    true,
                    theme,
                )
                .relative()
                .children(layout_probe(|| format!("edit:style:{}", style.key())))
                .on_click(cx.listener(move |this, _, _, cx| this.set_style(style, cx)))
            })
            .collect();
        panel_row("Style", theme).child(
            div()
                .flex_1()
                .child(crate::settings_ui::radio_group(styles)),
        )
    }

    fn render_color(&self, item: &Item, cx: &mut Context<Self>) -> Div {
        let theme = self.theme;
        let swatch_color = match item.color {
            ItemColor::Auto => theme.accent,
            ItemColor::Rgb(color) => color,
        };
        panel_row("Color", theme)
            .child(
                div()
                    .id("stats-color-swatch")
                    .relative()
                    .flex_none()
                    .size(px(30.0))
                    .rounded(px(3.0))
                    .border_1()
                    .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.3))
                    .bg(rgb(swatch_color))
                    .cursor_pointer()
                    .children(layout_probe(|| "edit:color".to_owned()))
                    .on_click(cx.listener(|this, _, window, cx| {
                        this.toggle_picker(window, cx);
                    })),
            )
            .child(
                panel_button("auto", "Auto", item.color == ItemColor::Auto, theme)
                    .on_click(cx.listener(|this, _, _, cx| this.set_color(ItemColor::Auto, cx))),
            )
    }

    fn render_item_panel(&self, index: usize, cx: &mut Context<Self>) -> Option<Div> {
        let item = self.model.items.get(index)?;
        let theme = self.theme;
        let hint = if self.keys.editing {
            tr(
                "Left and Right: style · C: color · A: accent · L: label · Delete: remove · Escape: done",
            )
        } else {
            tr("Arrows: move · Enter: edit · Delete: remove · Tab: next · Escape: done")
        };
        Some(
            div()
                .mt_3()
                .p_3()
                .rounded(px(4.0))
                .border_1()
                .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.1))
                .child(
                    div()
                        .text_color(rgb(theme.foreground))
                        .child(tr(metric_title(item.metric)).to_owned()),
                )
                .child(self.render_styles(item, cx))
                .child(self.render_color(item, cx))
                .children(
                    self.picker
                        .as_ref()
                        .map(|(picker, _)| div().mt_2().child(picker.clone())),
                )
                .child(panel_row("Label", theme).child(div().flex_1().child(self.label.clone())))
                .child(
                    div().flex().mt_3().child(
                        panel_button("remove", "Remove", false, theme)
                            .on_click(cx.listener(move |this, _, _, cx| this.remove(index, cx))),
                    ),
                )
                .child(
                    div()
                        .mt_2()
                        .text_size(px(12.0))
                        .text_color(Hsla::from(rgb(theme.foreground)).opacity(0.5))
                        .child(hint),
                ),
        )
    }
}

/// A line of the item panel: its name, then the controls.
fn panel_row(title: &str, theme: Theme) -> Div {
    div().flex().items_center().gap_2().mt_2().child(
        div()
            .w(px(70.0))
            .flex_none()
            .text_color(Hsla::from(rgb(theme.foreground)).opacity(0.5))
            .child(tr(title).to_owned()),
    )
}

fn panel_button(id: &'static str, label: &str, active: bool, theme: Theme) -> Stateful<Div> {
    div()
        .id(id)
        .relative()
        .px_3()
        .h(px(30.0))
        .flex()
        .items_center()
        .rounded(px(4.0))
        .border_1()
        .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.2))
        .when(active, |b| {
            b.bg(rgb(theme.selection_bg))
                .text_color(rgb(theme.selection_fg))
        })
        .when(!active, |b| b.bg(rgb(theme.chrome)))
        .cursor_pointer()
        .child(tr(label).to_owned())
        .children(layout_probe(move || format!("edit:{id}")))
}

impl Render for StatsEditor {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let focused = self.focus.is_focused(window);
        let muted = Hsla::from(rgb(theme.foreground)).opacity(0.5);
        let preview = self.render_preview(focused, cx);
        let palette = self.render_palette(focused, cx);
        let panel = match self.model.selected() {
            Some(index) => self.render_item_panel(index, cx),
            None => None,
        };
        div()
            .id("stats-editor")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .flex()
            .flex_col()
            .px_2()
            .pb_4()
            .child(div().mb_2().text_color(muted).child(tr("Preview")))
            .child(preview)
            .child(
                div()
                    .mt_3()
                    .mb_2()
                    .text_color(muted)
                    .child(tr("Available metrics")),
            )
            .child(palette)
            .children(panel)
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;
    use crate::stats_bar::{Item, ItemColor, Metric, Style};

    fn model() -> Model {
        Model::new(vec![
            Item::new(Metric::Cpu),
            Item::new(Metric::Ram),
            Item::new(Metric::Disk),
            Item::new(Metric::Net),
        ])
    }

    #[test]
    fn reorder_moves_item() {
        let mut m = model();
        m.select(Some(3));
        m.move_item(3, 0);
        let metrics: Vec<_> = m.items().iter().map(|i| i.metric).collect();
        assert_eq!(
            metrics,
            [Metric::Net, Metric::Cpu, Metric::Ram, Metric::Disk]
        );
        // The moved item stays selected; arrows move it one step, never past the ends.
        assert_eq!(m.selected(), Some(0));
        m.step_selected(-1);
        assert_eq!(m.selected(), Some(0));
        m.step_selected(1);
        assert_eq!(m.items()[1].metric, Metric::Net);
        assert_eq!(m.selected(), Some(1));
        // A metric dropped from the palette goes where it lands, and leaves the palette.
        assert!(m.palette().contains(&Metric::Load1));
        m.insert(Metric::Load1, 2);
        assert_eq!(m.items()[2].metric, Metric::Load1);
        assert!(!m.palette().contains(&Metric::Load1));
        // Twice is once.
        m.insert(Metric::Load1, 0);
        assert_eq!(
            m.items()
                .iter()
                .filter(|i| i.metric == Metric::Load1)
                .count(),
            1
        );
        assert_eq!(m.items()[0].metric, Metric::Load1);
        m.remove(0);
        assert!(m.palette().contains(&Metric::Load1));
        m.reset();
        assert_eq!(m.items(), model().items());
    }

    #[test]
    fn style_change_updates_preview_model() {
        let mut m = model();
        m.set_style(0, Style::Sparkline);
        m.set_color(0, ItemColor::Rgb(0x00e5_534b));
        m.set_label(0, "  ");
        assert_eq!(m.items()[0].style, Style::Sparkline);
        assert_eq!(m.items()[0].color, ItemColor::Rgb(0x00e5_534b));
        // A blank label is the default one.
        assert_eq!(m.items()[0].label, None);
        m.set_label(0, "Proc");
        assert_eq!(m.items()[0].label.as_deref(), Some("Proc"));
        // The preview draws what the bar draws: the same parts for the same item.
        let parts = crate::stats_bar::parts(&m.items()[0]);
        assert!(parts.graph && !parts.number);
        m.cycle_style(0, 1);
        assert_eq!(m.items()[0].style, Style::Gauge);
        let parts = crate::stats_bar::parts(&m.items()[0]);
        assert!(parts.gauge);
        // Out of range does nothing.
        m.set_style(99, Style::Gauge);
        assert_eq!(m.items().len(), 4);
    }

    fn press(m: &mut Model, keys: &mut Keys, key: &str) -> KeyOutcome {
        handle_key(m, keys, key, false, false)
    }

    #[test]
    fn delete_then_move_keeps_a_selection() {
        let mut m = model();
        let mut keys = Keys::default();
        // Tab to the third item (Disk), delete it: Network, its neighbour, is selected.
        for _ in 0..3 {
            press(&mut m, &mut keys, "tab");
        }
        assert_eq!(keys.cursor, Some(Cursor::Item(2)));
        let out = press(&mut m, &mut keys, "delete");
        assert!(out.changed);
        assert_eq!(m.selected(), Some(2));
        assert_eq!(m.items()[2].metric, Metric::Net);
        assert_eq!(keys.cursor, Some(Cursor::Item(2)));
        // Left moves it, and only a real move counts as a change.
        let out = press(&mut m, &mut keys, "left");
        assert!(out.changed);
        assert_eq!(m.items()[1].metric, Metric::Net);
        assert_eq!(keys.cursor, Some(Cursor::Item(1)));
        press(&mut m, &mut keys, "left");
        let out = press(&mut m, &mut keys, "left");
        assert!(!out.changed, "already first: nothing to save");
        // Enter edits the selected item; its panel exists.
        press(&mut m, &mut keys, "enter");
        assert!(keys.editing && m.selected().is_some());
        // Deleting the last item leaves nothing selected and nothing to edit.
        let mut one = Model::new(vec![Item::new(Metric::Cpu)]);
        let mut keys = Keys::default();
        press(&mut one, &mut keys, "tab");
        press(&mut one, &mut keys, "delete");
        assert_eq!(one.selected(), None);
        assert_eq!(keys.cursor, None);
        let out = press(&mut one, &mut keys, "enter");
        assert!(!keys.editing && !out.changed);
    }

    #[test]
    fn escape_cancels_a_drag_without_dropping() {
        let mut m = model();
        let mut keys = Keys::default();
        press(&mut m, &mut keys, "tab");
        let before = (m.clone(), keys);
        let out = handle_key(&mut m, &mut keys, "escape", false, true);
        assert!(out.then == Then::CancelDrag && out.handled);
        assert!(!out.changed);
        assert_eq!((m.clone(), keys), before);
        // Without a drag, Escape leaves the editor.
        let out = press(&mut m, &mut keys, "escape");
        assert_eq!(out.then, Then::Leave);
        assert_eq!(keys.cursor, None);
    }
}
