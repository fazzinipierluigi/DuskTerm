//! Command palette, profile selector and single-line prompts.

use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use dt_ui::fuzzy::fuzzy_rank;
use gpui::{
    Context, EventEmitter, FocusHandle, InteractiveElement, IntoElement, KeyDownEvent, MouseButton,
    ParentElement, Render, StatefulInteractiveElement, Styled, Window, div, font, px, rgb,
};

const WIDTH: f32 = 560.0;
const VISIBLE_ROWS: usize = 12;

/// What the overlay is choosing.
#[cfg_attr(
    not(feature = "ssh"),
    allow(dead_code, reason = "used by the ssh feature")
)]
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum PaletteKind {
    Commands,
    Profiles,
    Schemes,
    ModulePick,
    SshTrust,
    Password,
    Rename,
}

/// One selectable row.
#[derive(Clone, Debug)]
pub struct PaletteItem {
    pub id: String,
    pub title: String,
    pub detail: Option<String>,
}

/// Result of the overlay.
#[derive(Clone, Debug)]
pub enum PaletteEvent {
    Dismissed,
    Chosen(String),
    Text(String),
}

/// A keyboard-driven overlay.
pub struct Palette {
    pub(crate) kind: PaletteKind,
    items: Vec<PaletteItem>,
    titles: Vec<String>,
    query: String,
    matches: Vec<usize>,
    selected: usize,
    focus: FocusHandle,
    theme: Theme,
    /// Password prompts: save the password after a successful login, as Tabby's "Remember".
    pub(crate) remember: bool,
}

impl EventEmitter<PaletteEvent> for Palette {}

impl Palette {
    pub fn new(
        kind: PaletteKind,
        items: Vec<PaletteItem>,
        query: String,
        theme: Theme,
        cx: &mut Context<Self>,
    ) -> Self {
        let titles = items.iter().map(|item| item.title.clone()).collect();
        let mut palette = Self {
            kind,
            items,
            titles,
            query,
            matches: Vec::new(),
            selected: 0,
            focus: cx.focus_handle(),
            theme,
            remember: false,
        };
        palette.refilter();
        palette
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    fn refilter(&mut self) {
        self.matches = fuzzy_rank(&self.query, &self.titles);
        self.selected = 0;
    }

    fn confirm(&self, cx: &mut Context<Self>) {
        if matches!(self.kind, PaletteKind::Rename | PaletteKind::Password) {
            let text = if self.kind == PaletteKind::Password {
                self.query.clone()
            } else {
                self.query.trim().to_owned()
            };
            cx.emit(PaletteEvent::Text(text));
        } else if let Some(item) = self
            .matches
            .get(self.selected)
            .and_then(|i| self.items.get(*i))
        {
            cx.emit(PaletteEvent::Chosen(item.id.clone()));
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        cx.stop_propagation();
        let keystroke = &event.keystroke;
        let count = self.matches.len();
        match keystroke.key.as_str() {
            "escape" => cx.emit(PaletteEvent::Dismissed),
            // A held key must not confirm a choice that appeared while it was down.
            "enter" if event.is_held => {}
            "enter" => self.confirm(cx),
            "tab" if self.kind == PaletteKind::Password => self.remember = !self.remember,
            "up" if count > 0 => self.selected = (self.selected + count - 1) % count,
            "down" if count > 0 => self.selected = (self.selected + 1) % count,
            "backspace" => {
                self.query.pop();
                self.refilter();
            }
            _ => {
                let held = keystroke.modifiers;
                if !held.control
                    && !held.alt
                    && !held.platform
                    && let Some(text) = &keystroke.key_char
                    && !text.chars().any(char::is_control)
                {
                    self.query.push_str(text);
                    self.refilter();
                }
            }
        }
        cx.notify();
    }

    fn placeholder(&self) -> &'static str {
        match self.kind {
            PaletteKind::Commands => "Type a command",
            PaletteKind::Profiles => "Choose a profile",
            PaletteKind::Schemes => "Choose a color scheme",
            PaletteKind::ModulePick => "Choose an item",
            PaletteKind::SshTrust => "Check the server key",
            PaletteKind::Password => "Password",
            PaletteKind::Rename => "Tab name, empty to reset",
        }
    }
}

impl Render for Palette {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let first = self.selected.saturating_sub(VISIBLE_ROWS - 1);
        let mut list = div().flex().flex_col();
        for (row, &index) in self
            .matches
            .iter()
            .enumerate()
            .skip(first)
            .take(VISIBLE_ROWS)
        {
            let Some(item) = self.items.get(index) else {
                continue;
            };
            let chosen = item.id.clone();
            let mut entry = div()
                .id(("palette-row", row))
                .flex()
                .justify_between()
                .gap_4()
                .px_3()
                .py_1()
                .cursor_pointer()
                .text_color(rgb(theme.foreground))
                .child(item.title.clone())
                .children(
                    item.detail
                        .clone()
                        .map(|detail| div().text_color(rgb(theme.muted)).child(detail)),
                )
                .on_click(
                    cx.listener(move |_, _, _, cx| cx.emit(PaletteEvent::Chosen(chosen.clone()))),
                );
            if row == self.selected {
                entry = entry
                    .bg(rgb(theme.selection_bg))
                    .text_color(rgb(theme.selection_fg));
            }
            list = list.child(entry);
        }
        let shown = if self.query.is_empty() {
            self.placeholder().to_owned()
        } else if self.kind == PaletteKind::Password {
            "•".repeat(self.query.chars().count())
        } else {
            format!("{}▏", self.query)
        };
        let input_color = if self.query.is_empty() {
            theme.muted
        } else {
            theme.foreground
        };
        div()
            .absolute()
            .top_0()
            .left_0()
            .size_full()
            .occlude()
            .flex()
            .justify_center()
            .items_start()
            .pt(px(48.0))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.emit(PaletteEvent::Dismissed)),
            )
            .child(
                div()
                    .track_focus(&self.focus)
                    .on_key_down(cx.listener(Self::on_key))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .w(px(WIDTH))
                    .h_auto()
                    .max_h(px(420.0))
                    .overflow_hidden()
                    .flex()
                    .flex_col()
                    .bg(rgb(theme.panel))
                    .border_1()
                    .border_color(rgb(theme.accent))
                    .rounded_md()
                    .font(font(FONT_FAMILY))
                    .text_size(px(14.0))
                    .child(
                        div()
                            .px_3()
                            .py_2()
                            .text_color(rgb(input_color))
                            .child(shown),
                    )
                    .children(
                        (self.kind == PaletteKind::Password).then(|| self.render_remember(cx)),
                    )
                    .child(list),
            )
    }
}

impl Palette {
    fn render_remember(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let mark = if self.remember { "[x]" } else { "[ ]" };
        div()
            .id("palette-remember")
            .px_3()
            .pb_2()
            .cursor_pointer()
            .text_color(rgb(self.theme.muted))
            .child(format!("{mark} Remember (Tab)"))
            .on_click(cx.listener(|this, _, _, cx| {
                this.remember = !this.remember;
                cx.notify();
            }))
    }
}
