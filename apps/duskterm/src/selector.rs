//! The selector modal, as Tabby's `SelectorModalComponent`: a large input, options grouped
//! under bold headers, the selected row's BACKSPACE and ENTER badges, and its keys.

use crate::icons;
use dt_core::i18n::tr;
use dt_core::selector::{SelectorOption, filter, option_text};
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use gpui::{
    ClipboardItem, Context, EventEmitter, FocusHandle, KeyDownEvent, MouseButton, Render,
    SharedString, Window, div, font, prelude::*, px, rgb, svg,
};

/// Rows `PageUp` and `PageDown` move, as Tabby.
const PAGE: usize = 10;
/// Bootstrap's default modal width, which Tabby's selector uses.
const WIDTH: f32 = 500.0;

/// Keys the selector handles itself.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum Key {
    Up,
    Down,
    PageUp,
    PageDown,
    Enter,
    Backspace,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum KeyResult {
    Handled,
    /// The key edits the typed text instead.
    EditText,
    /// Enter on an option.
    Choose,
}

/// What the selector shows and which row is selected, without any UI.
pub(crate) struct SelectorState {
    options: Vec<SelectorOption>,
    query: String,
    shown: Vec<usize>,
    selected: usize,
}

impl SelectorState {
    pub(crate) fn new(options: Vec<SelectorOption>) -> Self {
        let shown = filter(&options, "");
        Self {
            options,
            query: String::new(),
            shown,
            selected: 0,
        }
    }

    pub(crate) fn query(&self) -> &str {
        &self.query
    }

    /// Adds rows that arrived after the selector opened; the typed text filters them too and
    /// the selected row stays the same.
    #[cfg_attr(not(feature = "tmux"), allow(dead_code))]
    pub(crate) fn add_options(&mut self, options: Vec<SelectorOption>) {
        let selected = self.shown.get(self.selected).copied();
        self.options.extend(options);
        self.shown = filter(&self.options, &self.query);
        self.selected = selected
            .and_then(|index| self.shown.iter().position(|&shown| shown == index))
            .unwrap_or(0);
    }

    /// Replaces the typed text and filters again; the selected row stays in range, as Tabby.
    pub(crate) fn set_query(&mut self, query: &str) {
        query.clone_into(&mut self.query);
        self.shown = filter(&self.options, &self.query);
        self.selected = self.selected.min(self.shown.len().saturating_sub(1));
    }

    pub(crate) fn shown(&self) -> Vec<&SelectorOption> {
        self.shown
            .iter()
            .map(|&index| &self.options[index])
            .collect()
    }

    pub(crate) fn selected(&self) -> Option<&SelectorOption> {
        self.shown
            .get(self.selected)
            .map(|&index| &self.options[index])
    }

    #[cfg(test)]
    pub(crate) fn selected_id(&self) -> Option<&str> {
        self.selected().map(|option| option.id.as_str())
    }

    /// Tabby's `canEditSelected`: Backspace on an empty query fills the selected option's text.
    pub(crate) fn can_edit_selected(&self) -> bool {
        self.query.is_empty()
            && self
                .selected()
                .is_some_and(|option| option.free_input_equivalent.is_some())
            && self
                .options
                .iter()
                .any(|option| option.free_input_pattern.is_some())
    }

    pub(crate) fn key(&mut self, key: Key) -> KeyResult {
        let count = self.shown.len();
        if count == 0 {
            return if key == Key::Backspace {
                KeyResult::EditText
            } else {
                KeyResult::Handled
            };
        }
        match key {
            Key::Up => self.selected = (self.selected + count - 1) % count,
            Key::Down => self.selected = (self.selected + 1) % count,
            Key::PageUp => self.selected -= PAGE.min(self.selected),
            Key::PageDown => self.selected += PAGE.min(count - 1 - self.selected),
            Key::Enter => return KeyResult::Choose,
            Key::Backspace => {
                if !self.can_edit_selected() {
                    return KeyResult::EditText;
                }
                let text = self
                    .selected()
                    .and_then(|option| option.free_input_equivalent.clone())
                    .unwrap_or_default();
                self.set_query(&text);
            }
        }
        KeyResult::Handled
    }
}

/// What the selector asks of its owner.
pub(crate) enum SelectorEvent {
    Chosen { id: String, query: String },
    Dismissed,
}

pub(crate) struct Selector {
    state: SelectorState,
    placeholder: SharedString,
    theme: Theme,
    focus: FocusHandle,
}

impl EventEmitter<SelectorEvent> for Selector {}

impl Selector {
    pub(crate) fn new(
        placeholder: &str,
        options: Vec<SelectorOption>,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            state: SelectorState::new(options),
            placeholder: SharedString::from(tr(placeholder).to_owned()),
            theme,
            focus,
        }
    }

    /// See [`SelectorState::add_options`].
    #[cfg_attr(not(feature = "tmux"), allow(dead_code))]
    pub(crate) fn add_options(&mut self, options: Vec<SelectorOption>, cx: &mut Context<Self>) {
        self.state.add_options(options);
        cx.notify();
    }

    /// Group and name of each shown row, for the test dump.
    pub(crate) fn rows(&self) -> Vec<(Option<String>, String)> {
        let query = self.state.query();
        self.state
            .shown()
            .into_iter()
            .map(|option| (option.group.clone(), option_text(option, query)))
            .collect()
    }

    fn choose(&self, cx: &mut Context<Self>) {
        if let Some(option) = self.state.selected() {
            cx.emit(SelectorEvent::Chosen {
                id: option.id.clone(),
                query: self.state.query().to_owned(),
            });
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let keystroke = &event.keystroke;
        let held = keystroke.modifiers;
        let key = match keystroke.key.as_str() {
            "escape" => {
                cx.emit(SelectorEvent::Dismissed);
                return;
            }
            "up" if held.platform => Some(Key::PageUp),
            "down" if held.platform => Some(Key::PageDown),
            "up" => Some(Key::Up),
            "down" => Some(Key::Down),
            "pageup" => Some(Key::PageUp),
            "pagedown" => Some(Key::PageDown),
            // A held key must not confirm a choice that appeared while it was down.
            "enter" if event.is_held => None,
            "enter" => Some(Key::Enter),
            "backspace" => Some(Key::Backspace),
            _ => None,
        };
        match key.map(|key| self.state.key(key)) {
            Some(KeyResult::Choose) => self.choose(cx),
            Some(KeyResult::EditText) => {
                let mut query = self.state.query().to_owned();
                query.pop();
                self.state.set_query(&query);
            }
            Some(KeyResult::Handled) => {}
            None => {
                let text = if (held.control || held.platform) && keystroke.key == "v" {
                    cx.read_from_clipboard()
                        .and_then(|item: ClipboardItem| item.text())
                        .map(|text| text.replace(['\n', '\r'], " "))
                } else if !held.control && !held.alt && !held.platform {
                    keystroke
                        .key_char
                        .clone()
                        .filter(|text| !text.chars().any(char::is_control))
                } else {
                    None
                };
                if let Some(text) = text {
                    let query = format!("{}{text}", self.state.query());
                    self.state.set_query(&query);
                }
            }
        }
        cx.notify();
    }

    fn badge(&self, label: &'static str, icon: &'static str) -> gpui::Div {
        let theme = self.theme;
        div()
            .flex()
            .flex_none()
            .items_center()
            .gap(px(4.0))
            .ml_2()
            .px(px(6.0))
            .py(px(1.0))
            .rounded(px(4.0))
            .bg(rgb(theme.muted))
            .text_color(rgb(theme.background))
            .text_size(px(10.0))
            .font_weight(gpui::FontWeight::BOLD)
            .child(label)
            .child(
                svg()
                    .path(icon)
                    .size(px(10.0))
                    .text_color(rgb(theme.background)),
            )
    }
}

impl Render for Selector {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        // Never taller than the window below its top margin.
        let max_height = (f32::from(window.viewport_size().height) - 36.0).max(80.0);
        let query = self.state.query().to_owned();
        let has_groups = self
            .state
            .options
            .iter()
            .any(|option| option.group.is_some());
        let mut list = div()
            .id("selector-list")
            .flex()
            .flex_col()
            .flex_shrink()
            .min_h_0()
            .max_h(px(480.0))
            .overflow_y_scroll()
            .overflow_x_hidden()
            .px(px(15.0))
            .py(px(10.0));
        let mut previous_group: Option<Option<String>> = None;
        let can_edit = self.state.can_edit_selected();
        for (row, option) in self.state.shown().into_iter().enumerate() {
            if has_groups && previous_group.as_ref() != Some(&option.group) {
                let first = previous_group.is_none();
                previous_group = Some(option.group.clone());
                list = list.child(
                    div()
                        .px_4()
                        .mt(px(if first { 5.0 } else { 15.0 }))
                        .mb(px(10.0))
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(rgb(theme.foreground))
                        .truncate()
                        .child(option.group.clone().unwrap_or_default()),
                );
            }
            let selected = row == self.state.selected;
            let title = option_text(option, &query);
            let description = option
                .description
                .clone()
                .filter(|description| *description != title);
            let id = option.id.clone();
            let icon_color = option
                .color
                .as_deref()
                .and_then(|color| u32::from_str_radix(color.trim_start_matches('#'), 16).ok())
                .unwrap_or(if selected {
                    theme.selected_fg
                } else {
                    theme.foreground
                });
            list = list.child(
                div()
                    .id(("selector-row", row))
                    .flex()
                    .items_center()
                    .px_4()
                    .py(px(6.0))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .text_color(rgb(if selected {
                        theme.selected_fg
                    } else {
                        theme.foreground
                    }))
                    .when(selected, |item| item.bg(rgb(theme.selected_bg)))
                    .when(!selected, |item| {
                        item.hover(|item| {
                            item.bg(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.06))
                        })
                    })
                    .child(
                        svg()
                            .path(icons::for_font_awesome(option.icon.as_deref()))
                            .flex_none()
                            .size(px(14.0))
                            .text_color(rgb(icon_color)),
                    )
                    // The name gives way to nothing but the badges; both lines end in an
                    // ellipsis when the row is too narrow.
                    .child(
                        div()
                            .flex_shrink()
                            .min_w_0()
                            .ml(px(10.0))
                            .mr_2()
                            .truncate()
                            .child(title),
                    )
                    .children(description.map(|text| {
                        div()
                            .flex_1()
                            .min_w_0()
                            .truncate()
                            .text_color(rgb(theme.muted))
                            .child(text)
                    }))
                    .child(div().flex_1())
                    .when(selected && can_edit, |item| {
                        item.child(self.badge("BACKSPACE", icons::PENCIL))
                    })
                    .when(selected, |item| {
                        item.child(self.badge("ENTER", icons::ARROW_RIGHT))
                    })
                    .on_click(cx.listener(move |this, _, _, cx| {
                        let query = this.state.query().to_owned();
                        cx.emit(SelectorEvent::Chosen {
                            id: id.clone(),
                            query,
                        });
                    })),
            );
        }
        let input = if query.is_empty() {
            div()
                .text_color(gpui::Hsla::from(rgb(theme.muted)).opacity(0.8))
                .child(self.placeholder.clone())
        } else {
            div()
                .text_color(rgb(theme.foreground))
                .child(format!("{query}▏"))
        };
        // Tabby's modal: the dialog near the top, the input on top of the list.
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(28.0))
            .px_2()
            .pb_2()
            .bg(gpui::Hsla::from(rgb(0x00_00_00)).opacity(0.5))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(SelectorEvent::Dismissed)),
            )
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(WIDTH))
                    .max_w_full()
                    .max_h(px(max_height))
                    .flex()
                    .flex_col()
                    .overflow_hidden()
                    .rounded(px(6.0))
                    .bg(rgb(theme.panel))
                    .font(font(FONT_FAMILY))
                    .text_size(px(14.0))
                    .child(
                        div()
                            .px_4()
                            .py(px(10.0))
                            .text_size(px(18.0))
                            .bg(rgb(theme.background))
                            .flex_none()
                            .truncate()
                            .child(input),
                    )
                    .when(!self.state.shown.is_empty(), |dialog| dialog.child(list))
                    .children(crate::layout_probe::probe("selector", 15.0)),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn option(id: &str, equivalent: Option<&str>) -> SelectorOption {
        SelectorOption {
            id: id.to_owned(),
            name: id.to_owned(),
            free_input_equivalent: equivalent.map(str::to_owned),
            ..SelectorOption::default()
        }
    }

    fn quick() -> SelectorOption {
        SelectorOption {
            id: "quick".to_owned(),
            name: tr("Quick connect").to_owned(),
            free_input_pattern: Some(tr("Connect to \"%s\"...").to_owned()),
            ..SelectorOption::default()
        }
    }

    fn many(count: usize) -> Vec<SelectorOption> {
        (0..count)
            .map(|i| option(&format!("o{i:02}"), None))
            .collect()
    }

    #[test]
    fn late_rows_keep_the_selection_and_the_filter() {
        let mut state = SelectorState::new(many(3));
        state.key(Key::Down);
        state.add_options(vec![option("tmux: work", None)]);
        assert_eq!(state.selected_id(), Some("o01"));
        assert_eq!(state.shown().len(), 4);
        state.set_query("work");
        state.add_options(vec![option("tmux: play", None)]);
        assert_eq!(state.selected_id(), Some("tmux: work"));
        assert_eq!(state.shown().len(), 1);
    }

    #[test]
    fn selected_index_wraps() {
        let mut state = SelectorState::new(many(3));
        assert_eq!(state.key(Key::Up), KeyResult::Handled);
        assert_eq!(state.selected_id(), Some("o02"));
        state.key(Key::Down);
        assert_eq!(state.selected_id(), Some("o00"));
    }

    #[test]
    fn page_keys_move_ten() {
        let mut state = SelectorState::new(many(25));
        state.key(Key::PageDown);
        assert_eq!(state.selected_id(), Some("o10"));
        state.key(Key::PageDown);
        state.key(Key::PageDown);
        assert_eq!(state.selected_id(), Some("o24"));
        state.key(Key::PageUp);
        assert_eq!(state.selected_id(), Some("o14"));
        let mut few = SelectorState::new(many(3));
        few.key(Key::PageUp);
        assert_eq!(few.selected_id(), Some("o00"));
    }

    #[test]
    fn backspace_fills_the_equivalent() {
        let mut state = SelectorState::new(vec![option("web", Some("dusk@web.test")), quick()]);
        assert!(state.can_edit_selected());
        assert_eq!(state.key(Key::Backspace), KeyResult::Handled);
        assert_eq!(state.query(), "dusk@web.test");
        // With a query, Backspace edits the text as usual.
        assert_eq!(state.key(Key::Backspace), KeyResult::EditText);
        // Without free-input options there is nothing to fill.
        let mut plain = SelectorState::new(vec![option("web", Some("dusk@web.test"))]);
        assert!(!plain.can_edit_selected());
        assert_eq!(plain.key(Key::Backspace), KeyResult::EditText);
    }

    #[test]
    fn typing_refilters_and_keeps_selection_in_range() {
        let mut state =
            SelectorState::new(vec![option("alpha", None), option("beta", None), quick()]);
        state.key(Key::Down);
        state.set_query("alp");
        assert_eq!(state.selected_id(), Some("quick"));
        state.set_query("zzz");
        assert_eq!(state.shown().len(), 1);
        assert_eq!(state.selected_id(), Some("quick"));
        let mut empty = SelectorState::new(vec![option("alpha", None)]);
        empty.set_query("zzz");
        assert_eq!(empty.key(Key::Enter), KeyResult::Handled);
        assert_eq!(empty.selected_id(), None);
    }
}
