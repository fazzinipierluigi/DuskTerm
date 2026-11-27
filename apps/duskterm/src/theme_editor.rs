//! The custom UI theme editor (Settings > Window, "Customize…"): a panel at the right of the
//! settings page, so the window behind it previews the draft while it is edited. It starts from
//! any theme: the current look, a built-in theme (always copied, never edited in place) or a
//! custom one (edited as it is). Each of the owner's ten colors and the AI violet has a swatch
//! that opens the tab color picker, a hex field and its contrast, with a warning below 4.5:1
//! that never blocks the color. Save writes `themes/<name>.toml` in the configuration folder.
//!
//! Keys: Tab and Shift+Tab move between Start from, Name and the hex fields; Left and Right on
//! Start from change it; Enter or Ctrl+S saves; Escape closes.

use crate::color_picker::{ColorPicker, ColorPickerEvent, format_hex};
use crate::text_field::{TextField, TextFieldEvent};
use dt_core::i18n::{tr, tr_with};
use dt_core::theme::{MIN_CONTRAST, Theme, ThemeColor, UiTheme, builtin_ui_themes, is_dark};
use dt_core::ui_themes::ThemeDraft;
use dt_render::FONT_FAMILY;
use gpui::{
    AppContext, Context, Entity, EventEmitter, FocusHandle, Hsla, KeyDownEvent, MouseButton,
    Render, SharedString, Subscription, Window, div, font, prelude::*, px, rgb,
};
use std::path::PathBuf;

/// The panel's width; a narrower window gives it all its width.
const WIDTH: f32 = 400.0;
const COLORS: usize = ThemeColor::ALL.len();

pub(crate) enum ThemeEditorEvent {
    /// The draft changed: the window shows it.
    Preview(Box<ThemeDraft>),
    /// The draft was written; `previous` is the name it was saved as before, for a rename.
    Saved {
        name: String,
        previous: Option<String>,
        dark: bool,
    },
    /// Delete was pressed on a saved custom theme: the settings page asks first.
    Delete(String),
    Closed,
}

/// One entry of Start from.
struct Source {
    label: String,
    theme: UiTheme,
    custom: bool,
}

pub(crate) struct ThemeEditor {
    draft: ThemeDraft,
    /// The current look when the editor opened, the first entry of Start from.
    current: UiTheme,
    sources: Vec<Source>,
    source: usize,
    custom: Vec<UiTheme>,
    dir: PathBuf,
    name: Entity<TextField>,
    hex: Vec<Entity<TextField>>,
    invalid: [bool; COLORS],
    error: Option<String>,
    notice: Option<String>,
    /// The color whose picker is open under its row.
    picker: Option<(usize, Entity<ColorPicker>, Subscription)>,
    source_focus: FocusHandle,
    theme: Theme,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ThemeEditorEvent> for ThemeEditor {}

/// `base`, or `base 2` and so on when that is taken.
fn fresh_name(base: &str, taken: &[&str]) -> String {
    if !taken.contains(&base) {
        return base.to_owned();
    }
    (2..=taken.len() + 2)
        .map(|n| format!("{base} {n}"))
        .find(|candidate| !taken.contains(&candidate.as_str()))
        .unwrap_or_else(|| base.to_owned())
}

impl ThemeEditor {
    /// `look` is the window's current look and `shown` the UI theme in effect: a custom theme
    /// is edited, any other theme gives a new copy.
    pub(crate) fn new(
        look: &Theme,
        shown: &str,
        custom: Vec<UiTheme>,
        dir: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = *look;
        let current = UiTheme::from_resolved(tr("Current look"), look);
        let name = cx.new(|cx| TextField::new("", tr("Theme name"), theme, cx));
        let mut subscriptions =
            vec![
                cx.subscribe_in(&name, window, |this, _, event, window, cx| {
                    this.on_name(event, window, cx);
                }),
            ];
        let hex: Vec<Entity<TextField>> = (0..COLORS)
            .map(|_| cx.new(|cx| TextField::new("", "#000000", theme, cx)))
            .collect();
        for (index, field) in hex.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                field,
                window,
                move |this, _, event, window, cx| {
                    this.on_hex(index, event, window, cx);
                },
            ));
        }
        let mut editor = Self {
            draft: ThemeDraft::copy_of(&current, &[]),
            current,
            sources: Vec::new(),
            source: 0,
            custom,
            dir,
            name,
            hex,
            invalid: [false; COLORS],
            error: None,
            notice: None,
            picker: None,
            source_focus: cx.focus_handle(),
            theme,
            _subscriptions: subscriptions,
        };
        editor.build_sources();
        let source = editor
            .sources
            .iter()
            .position(|source| source.theme.name == shown && source.custom)
            .or_else(|| {
                editor
                    .sources
                    .iter()
                    .position(|source| source.theme.name == shown)
            })
            .unwrap_or(0);
        editor.pick_source(source, cx);
        window.focus(&editor.name.read(cx).focus_handle());
        editor
    }

    fn build_sources(&mut self) {
        let mut sources = vec![Source {
            label: tr("Current look").to_owned(),
            theme: self.current.clone(),
            custom: false,
        }];
        sources.extend(builtin_ui_themes().iter().map(|theme| Source {
            label: tr(&theme.name).to_owned(),
            theme: theme.clone(),
            custom: false,
        }));
        sources.extend(self.custom.iter().map(|theme| Source {
            label: theme.name.clone(),
            theme: theme.clone(),
            custom: true,
        }));
        self.sources = sources;
    }

    fn custom_names(&self) -> Vec<String> {
        self.custom.iter().map(|theme| theme.name.clone()).collect()
    }

    /// Starts from entry `index` of Start from.
    fn pick_source(&mut self, index: usize, cx: &mut Context<Self>) {
        let Some(source) = self.sources.get(index) else {
            return;
        };
        self.source = index;
        let names = self.custom_names();
        let taken: Vec<&str> = names.iter().map(String::as_str).collect();
        self.draft = if source.custom {
            ThemeDraft::edit(&source.theme)
        } else if index == 0 {
            let mut theme = source.theme.clone();
            theme.name = fresh_name(tr("My theme"), &taken);
            ThemeDraft {
                theme,
                editing: None,
            }
        } else {
            ThemeDraft::copy_of(&source.theme, &taken)
        };
        self.load_draft(cx);
    }

    /// Shows the draft in every field.
    fn load_draft(&mut self, cx: &mut Context<Self>) {
        let name = self.draft.theme.name.clone();
        self.name.update(cx, |field, cx| field.set_text(&name, cx));
        for (field, color) in self.hex.iter().zip(ThemeColor::ALL) {
            let text = format_hex(color.get(&self.draft.theme));
            field.update(cx, |field, cx| field.set_text(&text, cx));
        }
        self.invalid = [false; COLORS];
        self.error = None;
        self.picker = None;
        self.preview(cx);
    }

    fn preview(&self, cx: &mut Context<Self>) {
        cx.emit(ThemeEditorEvent::Preview(Box::new(self.draft.clone())));
        cx.notify();
    }

    /// The custom themes changed on disk, after a save or a delete.
    pub(crate) fn set_custom(&mut self, custom: Vec<UiTheme>, cx: &mut Context<Self>) {
        if custom == self.custom {
            return;
        }
        self.custom = custom;
        self.build_sources();
        if let Some(editing) = &self.draft.editing
            && let Some(index) = self
                .sources
                .iter()
                .position(|source| source.custom && source.theme.name == *editing)
        {
            self.source = index;
        }
        self.source = self.source.min(self.sources.len().saturating_sub(1));
        cx.notify();
    }

    /// The window's look changed: the preview repaints the panel too.
    pub(crate) fn set_theme(&mut self, theme: Theme, cx: &mut Context<Self>) {
        if theme == self.theme {
            return;
        }
        self.theme = theme;
        for field in std::iter::once(&self.name).chain(&self.hex) {
            field.update(cx, |field, cx| field.set_theme(theme, cx));
        }
        cx.notify();
    }

    pub(crate) fn focus_handle(&self, cx: &gpui::App) -> FocusHandle {
        self.name.read(cx).focus_handle()
    }

    /// Start from (0), Name (1), then the hex fields.
    fn focus_index(&self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        match index % (COLORS + 2) {
            0 => window.focus(&self.source_focus),
            1 => window.focus(&self.name.read(cx).focus_handle()),
            field => window.focus(&self.hex[field - 2].read(cx).focus_handle()),
        }
        cx.notify();
    }

    fn step_focus(&self, from: usize, back: bool, window: &mut Window, cx: &mut Context<Self>) {
        let count = COLORS + 2;
        let next = if back {
            (from + count - 1) % count
        } else {
            (from + 1) % count
        };
        self.focus_index(next, window, cx);
    }

    fn on_name(&mut self, event: &TextFieldEvent, window: &mut Window, cx: &mut Context<Self>) {
        match event {
            TextFieldEvent::Changed => {
                self.draft.theme.name = self.name.read(cx).text().to_owned();
                self.error = None;
                self.preview(cx);
            }
            TextFieldEvent::Submit => self.save(cx),
            TextFieldEvent::Cancel => cx.emit(ThemeEditorEvent::Closed),
            TextFieldEvent::Next { back } => self.step_focus(1, *back, window, cx),
        }
    }

    fn on_hex(
        &mut self,
        index: usize,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Changed => {
                let text = self.hex[index].read(cx).text().to_owned();
                // An invalid value is refused: the draft keeps the last valid color.
                self.invalid[index] = self.draft.set_hex(ThemeColor::ALL[index], &text).is_err();
                self.error = None;
                self.preview(cx);
            }
            TextFieldEvent::Submit => self.save(cx),
            TextFieldEvent::Cancel => cx.emit(ThemeEditorEvent::Closed),
            TextFieldEvent::Next { back } => self.step_focus(index + 2, *back, window, cx),
        }
    }

    fn save(&mut self, cx: &mut Context<Self>) {
        if self.invalid.iter().any(|invalid| *invalid) {
            self.error = Some(tr("Fix the invalid colors first").to_owned());
            self.preview(cx);
            return;
        }
        let previous = self.draft.editing.clone();
        match self.draft.save(&self.dir, &self.custom_names()) {
            Ok(file) => {
                let file = file
                    .file_name()
                    .map_or_else(String::new, |name| name.to_string_lossy().into_owned());
                self.notice = Some(tr_with("Saved as themes/{file}", &[("file", &file)]));
                self.error = None;
                cx.emit(ThemeEditorEvent::Saved {
                    name: self.draft.theme.name.clone(),
                    previous,
                    dark: is_dark(self.draft.theme.background),
                });
            }
            Err(error) => {
                self.notice = None;
                self.error = Some(error);
            }
        }
        self.preview(cx);
    }

    fn duplicate(&mut self, cx: &mut Context<Self>) {
        let names = self.custom_names();
        let mut taken: Vec<&str> = names.iter().map(String::as_str).collect();
        taken.push(&self.draft.theme.name);
        self.draft = self.draft.duplicate(&taken);
        self.notice = Some(tr("A copy, not saved yet").to_owned());
        self.load_draft(cx);
    }

    fn delete(&mut self, cx: &mut Context<Self>) {
        if let Some(name) = self.draft.editing.clone() {
            cx.emit(ThemeEditorEvent::Delete(name));
        }
    }

    fn toggle_picker(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if self.picker.take().is_some_and(|(open, _, _)| open == index) {
            self.preview(cx);
            return;
        }
        let initial = ThemeColor::ALL[index].get(&self.draft.theme);
        let theme = self.theme;
        let picker = cx.new(|cx| ColorPicker::new(initial, theme, window, cx));
        let subscription = cx.subscribe_in(&picker, window, move |this, _, event, window, cx| {
            this.picker = None;
            if let ColorPickerEvent::Picked(color) = event {
                ThemeColor::ALL[index].set(&mut this.draft.theme, *color);
                let text = format_hex(*color);
                this.hex[index].update(cx, |field, cx| field.set_text(&text, cx));
                this.invalid[index] = false;
            }
            this.preview(cx);
            this.focus_index(index + 2, window, cx);
        });
        window.focus(&picker.read(cx).focus_handle());
        self.picker = Some((index, picker, subscription));
        self.preview(cx);
    }

    fn on_source_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let count = self.sources.len().max(1);
        match event.keystroke.key.as_str() {
            "right" | "down" => self.pick_source((self.source + 1) % count, cx),
            "left" | "up" => self.pick_source((self.source + count - 1) % count, cx),
            "tab" => self.step_focus(0, event.keystroke.modifiers.shift, window, cx),
            "escape" => cx.emit(ThemeEditorEvent::Closed),
            _ => return,
        }
        cx.stop_propagation();
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let held = event.keystroke.modifiers;
        if event.keystroke.key == "s" && (held.control || held.platform) {
            self.save(cx);
        }
        // The settings page behind the panel never acts on its keys.
        cx.stop_propagation();
    }

    /// Lines for `DUSKTERM_TEST_DUMP`.
    pub(crate) fn dump_lines(&self) -> Vec<String> {
        let colors: Vec<String> = ThemeColor::ALL
            .iter()
            .map(|color| format_hex(color.get(&self.draft.theme)))
            .collect();
        let invalid: Vec<String> = self
            .invalid
            .iter()
            .enumerate()
            .filter(|(_, invalid)| **invalid)
            .map(|(index, _)| index.to_string())
            .collect();
        vec![
            "theme_editor=open".to_owned(),
            format!(
                "theme_source={}",
                self.sources
                    .get(self.source)
                    .map_or("", |source| source.label.as_str())
            ),
            format!("theme_name={}", self.draft.theme.name),
            format!(
                "theme_editing={}",
                self.draft.editing.as_deref().unwrap_or("")
            ),
            format!("theme_colors={}", colors.join(",")),
            format!("theme_invalid={}", invalid.join(",")),
            format!("theme_error={}", self.error.as_deref().unwrap_or("")),
            format!("theme_notice={}", self.notice.as_deref().unwrap_or("")),
            format!(
                "theme_picker={}",
                self.picker
                    .as_ref()
                    .map_or_else(String::new, |(index, _, _)| index.to_string())
            ),
        ]
    }
}

fn faded(color: u32, opacity: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(opacity)
}

impl ThemeEditor {
    fn button(
        &self,
        id: &'static str,
        label: &str,
        color: Option<u32>,
        enabled: bool,
    ) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let button = div()
            .id(id)
            .relative()
            .px_3()
            .py_1()
            .rounded(px(4.0))
            .child(SharedString::from(tr(label).to_owned()))
            .children(crate::layout_probe::probe(id, 0.0));
        let button = match color {
            Some(color) => button
                .bg(rgb(color))
                .text_color(rgb(dt_core::theme::ensure_contrast(
                    theme.background,
                    color,
                    MIN_CONTRAST,
                ))),
            None => button
                .border_1()
                .border_color(faded(theme.foreground, 0.3))
                .text_color(rgb(theme.foreground)),
        };
        if enabled {
            button.cursor_pointer()
        } else {
            button.opacity(0.4)
        }
    }

    fn render_row(&self, index: usize, cx: &mut Context<Self>) -> gpui::Div {
        let theme = self.theme;
        let color = ThemeColor::ALL[index];
        let value = color.get(&self.draft.theme);
        let ratio = color.contrast(&self.draft.theme);
        let shown = format!("{ratio:.1}");
        let (contrast, contrast_color) = if ratio < MIN_CONTRAST {
            (
                tr_with("Low contrast {ratio}:1, below 4.5:1", &[("ratio", &shown)]),
                theme.warning,
            )
        } else {
            (
                tr_with("Contrast {ratio}:1", &[("ratio", &shown)]),
                theme.muted,
            )
        };
        let swatch = div()
            .id(("theme-swatch", index))
            .relative()
            .flex_none()
            .size(px(26.0))
            .rounded(px(4.0))
            .border_1()
            .border_color(faded(theme.foreground, 0.4))
            .bg(rgb(value))
            .cursor_pointer()
            .children(
                (index == 0)
                    .then(|| crate::layout_probe::probe("theme-swatch", 0.0))
                    .flatten(),
            )
            .on_click(
                cx.listener(move |this, _, window, cx| this.toggle_picker(index, window, cx)),
            );
        let mut row = div()
            .flex()
            .flex_col()
            .gap_1()
            .py_1()
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(swatch)
                    .child(div().flex_1().min_w_0().child(tr(color.title())))
                    .child(
                        div()
                            .flex_none()
                            .w(px(104.0))
                            .child(self.hex[index].clone()),
                    ),
            )
            .child(
                div()
                    .pl(px(34.0))
                    .text_size(px(12.0))
                    .text_color(rgb(contrast_color))
                    .child(contrast),
            );
        if self.invalid[index] {
            row = row.child(
                div()
                    .pl(px(34.0))
                    .text_size(px(12.0))
                    .text_color(rgb(theme.error))
                    .child(tr("Invalid hex value")),
            );
        }
        if let Some((open, picker, _)) = &self.picker
            && *open == index
        {
            row = row.child(div().pl(px(34.0)).child(picker.clone()));
        }
        row
    }
}

impl Render for ThemeEditor {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let label = |text: &str| {
            div()
                .text_size(px(12.0))
                .text_color(faded(theme.foreground, 0.7))
                .child(tr(text).to_owned())
        };
        let source_label = self
            .sources
            .get(self.source)
            .map_or_else(String::new, |source| source.label.clone());
        let source_focused = self.source_focus.is_focused(window);
        let source = crate::settings_ui::select_button("theme-source", source_label, true, theme)
            .track_focus(&self.source_focus)
            .on_key_down(cx.listener(Self::on_source_key))
            .when(source_focused, |button| {
                button.border_color(rgb(theme.primary))
            })
            .on_click(cx.listener(|this, _, window, cx| {
                window.focus(&this.source_focus);
                let count = this.sources.len().max(1);
                this.pick_source((this.source + 1) % count, cx);
            }));
        let editing = self.draft.editing.is_some();
        let valid = !self.invalid.iter().any(|invalid| *invalid);
        let rows: Vec<gpui::Div> = (0..COLORS)
            .map(|index| self.render_row(index, cx))
            .collect();
        div()
            .id("theme-editor")
            .absolute()
            .top_0()
            .right_0()
            .bottom_0()
            .w(px(WIDTH))
            .max_w_full()
            .occlude()
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .flex()
            .flex_col()
            .bg(rgb(theme.panel))
            .border_l_1()
            .border_color(faded(theme.foreground, 0.2))
            .font(font(FONT_FAMILY))
            .text_size(px(14.0))
            .text_color(rgb(theme.foreground))
            .children(crate::layout_probe::probe("theme-editor", 16.0))
            .child(
                div()
                    .id("theme-editor-body")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_3()
                            .p_4()
                            .child(
                                div()
                                    .text_size(px(20.0))
                                    .child(tr("Customize theme").to_owned()),
                            )
                            .child(
                                div()
                                    .text_size(px(12.0))
                                    .text_color(faded(theme.foreground, 0.7))
                                    .child(tr("The window shows the colors while you edit them. Contrast is measured on the background and the surface; for those two, with the text on them.").to_owned()),
                            )
                            .child(div().flex().flex_col().gap_1().child(label("Start from")).child(source))
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_1()
                                    .child(label("Name"))
                                    .child(self.name.clone()),
                            )
                            .children(rows),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_2()
                    .p_4()
                    .border_t_1()
                    .border_color(faded(theme.foreground, 0.2))
                    .children(
                        self.error
                            .clone()
                            .map(|error| div().text_color(rgb(theme.error)).child(error)),
                    )
                    .children(self.notice.clone().filter(|_| self.error.is_none()).map(|notice| {
                        div().text_color(faded(theme.foreground, 0.7)).child(notice)
                    }))
                    .child(
                        div()
                            .flex()
                            .flex_wrap()
                            .justify_end()
                            .gap_2()
                            .child(
                                self.button("theme-save", "Save", Some(theme.primary), valid)
                                    .on_click(cx.listener(|this, _, _, cx| this.save(cx))),
                            )
                            .child(
                                self.button("theme-duplicate", "Duplicate", None, true)
                                    .on_click(cx.listener(|this, _, _, cx| this.duplicate(cx))),
                            )
                            .when(editing, |buttons| {
                                buttons.child(
                                    self.button("theme-delete", "Delete", Some(theme.error), true)
                                        .on_click(cx.listener(|this, _, _, cx| this.delete(cx))),
                                )
                            })
                            .child(self.button("theme-close", "Close", None, true).on_click(
                                cx.listener(|_, _, _, cx| cx.emit(ThemeEditorEvent::Closed)),
                            )),
                    ),
            )
    }
}
