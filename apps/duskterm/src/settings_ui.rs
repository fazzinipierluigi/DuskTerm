//! Tabby's settings widgets: `form-line` rows, switches, dropdowns, number inputs, button
//! groups, headers and nav tabs. Sizes follow Tabby's stylesheet (`app/src/global.scss`,
//! `tabby-core/src/theme.new.scss`).
#![allow(
    dead_code,
    reason = "widgets for the settings pages that follow (plan tasks 5 to 10)"
)]

use crate::icons;
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use gpui::{
    AnyElement, Div, ElementId, Hsla, IntoElement, ParentElement, SharedString, Stateful, Styled,
    div, prelude::*, px, rgb, svg,
};

/// Tabby's `.content-box`.
pub(crate) const CONTENT_WIDTH: f32 = 600.0;
/// Inner padding of a settings card.
const CARD_PADDING: f32 = 8.0;
/// The narrowest a `form_line`'s title and description get before the control wraps under them.
const FORM_TEXT_MIN: f32 = 180.0;
pub(crate) const NOT_SUPPORTED: &str = "Not supported yet";

fn faded(color: u32, opacity: f32) -> Hsla {
    Hsla::from(rgb(color)).opacity(opacity)
}

/// Tabby's `.form-line`: title and muted description on the left, the control on the right.
pub(crate) fn form_line(
    title: impl Into<SharedString>,
    description: Option<SharedString>,
    control: impl IntoElement,
    selected: bool,
    theme: Theme,
) -> Div {
    // On a narrow page the control moves under the text instead of squeezing it into a column
    // of single words: the text never gets narrower than `FORM_TEXT_MIN`.
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap_y_2()
        .min_h(px(64.0))
        .py(px(10.0))
        .px_2()
        .rounded(px(4.0))
        .when(selected, |row| row.bg(faded(theme.foreground, 0.05)))
        .child(
            div()
                .flex()
                .flex_col()
                .flex_grow()
                .flex_shrink()
                .flex_basis(px(FORM_TEXT_MIN))
                .min_w_0()
                .mr_4()
                .child(
                    div()
                        .text_color(rgb(theme.foreground))
                        .truncate()
                        .child(title.into()),
                )
                .children(description.map(|text| {
                    div()
                        .text_size(px(13.0))
                        .text_color(faded(theme.foreground, 0.5))
                        .child(text)
                })),
        )
        .child(div().flex_none().max_w_full().child(control))
}

/// The description of a control `DuskTerm` does not support yet.
pub(crate) fn unsupported(description: Option<&str>) -> SharedString {
    let not_supported = tr(NOT_SUPPORTED);
    match description {
        Some(text) => format!("{}. {not_supported}", tr(text).trim_end_matches('.')).into(),
        None => not_supported.to_owned().into(),
    }
}

/// Bootstrap's switch, 2.5em wide, in Tabby's colors.
pub(crate) fn toggle(
    id: impl Into<ElementId>,
    on: bool,
    enabled: bool,
    theme: Theme,
) -> Stateful<Div> {
    let knob = div().size(px(14.0)).rounded_full().bg(if on {
        rgb(theme.background).into()
    } else {
        faded(theme.foreground, 0.5)
    });
    div()
        .id(id.into())
        .flex()
        .items_center()
        .w(px(40.0))
        .h(px(20.0))
        .px(px(3.0))
        .rounded_full()
        .border_1()
        .when(on, |switch| {
            switch
                .justify_end()
                .bg(rgb(theme.primary))
                .border_color(rgb(theme.primary))
        })
        .when(!on, |switch| {
            switch
                .justify_start()
                .bg(rgb(theme.chrome))
                .border_color(faded(theme.foreground, 0.25))
        })
        .when(enabled, Styled::cursor_pointer)
        .when(!enabled, |switch| switch.opacity(0.5))
        .child(knob)
}

/// Bootstrap's `select.form-control`, closed: the current choice and a chevron.
pub(crate) fn select_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    enabled: bool,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .items_center()
        .justify_between()
        .gap_2()
        .min_w(px(200.0))
        .h(px(32.0))
        .px_3()
        .rounded(px(4.0))
        .border_1()
        .border_color(faded(theme.foreground, 0.2))
        .bg(rgb(theme.chrome))
        .text_color(rgb(theme.foreground))
        .when(enabled, Styled::cursor_pointer)
        .when(!enabled, |button| button.opacity(0.5))
        .max_w_full()
        .child(div().flex_1().min_w_0().truncate().child(label.into()))
        .child(
            svg()
                .path(icons::CHEVRON_DOWN)
                .flex_none()
                .size(px(14.0))
                .text_color(faded(theme.foreground, 0.6)),
        )
}

/// One line of an open dropdown: an optgroup label or a choice.
pub(crate) enum MenuEntry {
    Group(SharedString),
    /// A line between groups of a context menu.
    Separator,
    Choice {
        label: SharedString,
        selected: bool,
        highlighted: bool,
    },
}

/// The open dropdown's list. `choice` gives each choice row its id and click handler.
pub(crate) fn select_menu(
    entries: Vec<MenuEntry>,
    theme: Theme,
    mut choice: impl FnMut(usize, Stateful<Div>) -> Stateful<Div>,
) -> Div {
    let mut menu = div()
        .flex()
        .flex_col()
        .min_w(px(200.0))
        .max_h(px(320.0))
        .py_1()
        .rounded(px(4.0))
        .border_1()
        .border_color(faded(theme.foreground, 0.2))
        .bg(rgb(theme.panel))
        .shadow_lg();
    let mut index = 0;
    for entry in entries {
        match entry {
            MenuEntry::Separator => {
                menu = menu.child(div().my_1().h(px(1.0)).bg(faded(theme.foreground, 0.15)));
            }
            MenuEntry::Group(label) => {
                menu = menu.child(
                    div()
                        .px_3()
                        .pt_2()
                        .pb_1()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(faded(theme.foreground, 0.6))
                        .child(label),
                );
            }
            MenuEntry::Choice {
                label,
                selected,
                highlighted,
            } => {
                let row = div()
                    .id(("select-choice", index))
                    .px_3()
                    .py_1()
                    .cursor_pointer()
                    .text_color(rgb(if highlighted {
                        theme.selected_fg
                    } else {
                        theme.foreground
                    }))
                    .when(highlighted, |row| row.bg(rgb(theme.selected_bg)))
                    .when(selected && !highlighted, |row| {
                        row.font_weight(gpui::FontWeight::BOLD)
                    })
                    .hover(|row| row.bg(faded(theme.foreground, 0.08)))
                    .child(label);
                menu = menu.child(choice(index, row));
                index += 1;
            }
        }
    }
    menu
}

/// Bootstrap's number input: the value between minus and plus steppers.
pub(crate) fn number_input(
    value: impl Into<SharedString>,
    enabled: bool,
    theme: Theme,
    minus: Stateful<Div>,
    plus: Stateful<Div>,
) -> Div {
    let stepper = |button: Stateful<Div>, label: &'static str| {
        button
            .flex()
            .items_center()
            .justify_center()
            .w(px(28.0))
            .h_full()
            .when(enabled, |button| {
                button
                    .cursor_pointer()
                    .hover(|button| button.bg(faded(theme.foreground, 0.08)))
            })
            .text_color(faded(theme.foreground, 0.7))
            .child(label)
    };
    div()
        .flex()
        .items_center()
        .h(px(32.0))
        .rounded(px(4.0))
        .border_1()
        .border_color(faded(theme.foreground, 0.2))
        .bg(rgb(theme.chrome))
        .when(!enabled, |input| input.opacity(0.5))
        .child(stepper(minus, "−"))
        .child(
            div()
                .min_w(px(80.0))
                .px_2()
                .flex()
                .justify_center()
                .text_color(rgb(theme.foreground))
                .child(value.into()),
        )
        .child(stepper(plus, "+"))
}

/// One button of Tabby's `btn-group` of radio buttons: an icon above or beside its label.
pub(crate) fn radio_button(
    id: impl Into<ElementId>,
    label: impl Into<SharedString>,
    icon: Option<&'static str>,
    active: bool,
    enabled: bool,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .flex()
        .flex_1()
        .items_center()
        .justify_center()
        .gap_2()
        .h(px(34.0))
        .px_3()
        .border_1()
        .border_color(faded(theme.foreground, 0.2))
        .when(active, |button| {
            button
                .bg(rgb(theme.selected_bg))
                .text_color(rgb(theme.selected_fg))
        })
        .when(!active, |button| {
            button
                .bg(rgb(theme.chrome))
                .text_color(rgb(theme.foreground))
        })
        .when(enabled, Styled::cursor_pointer)
        .when(!enabled, |button| button.opacity(0.5))
        .min_w_0()
        .children(icon.map(|path| {
            svg()
                .path(path)
                .flex_none()
                .size(px(14.0))
                .text_color(rgb(theme.foreground))
        }))
        .child(div().min_w_0().truncate().child(label.into()))
}

/// The buttons of a `btn-group`, joined with rounded outer corners.
pub(crate) fn radio_group(buttons: Vec<Stateful<Div>>) -> Div {
    let last = buttons.len().saturating_sub(1);
    div()
        .flex()
        .w_full()
        .children(buttons.into_iter().enumerate().map(|(index, button)| {
            let button = if index == 0 {
                button.rounded_l(px(4.0))
            } else {
                button
            };
            if index == last {
                button.rounded_r(px(4.0))
            } else {
                button
            }
        }))
}

/// Tabby's `h3` inside a settings page.
pub(crate) fn section_header(text: impl Into<SharedString>, theme: Theme) -> Div {
    div()
        .mt_4()
        .mb_2()
        .text_size(px(20.0))
        .font_weight(gpui::FontWeight::MEDIUM)
        .text_color(rgb(theme.foreground))
        .truncate()
        .child(text.into())
}

/// One tab of Tabby's `ul.nav-tabs`: uppercase, bold, underlined when active.
pub(crate) fn nav_tab(
    id: impl Into<ElementId>,
    title: &str,
    active: bool,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id.into())
        .mr(px(20.0))
        .py(px(5.0))
        .cursor_pointer()
        .border_b_2()
        .border_color(if active {
            rgb(theme.primary).into()
        } else {
            faded(theme.foreground, 0.0)
        })
        .font_weight(gpui::FontWeight::BOLD)
        .text_color(if active {
            rgb(theme.foreground).into()
        } else {
            faded(theme.foreground, 0.5)
        })
        .child(tr(title).to_uppercase())
}

/// The row of `nav_tab`s, with Tabby's bottom margin.
pub(crate) fn nav_tabs(tabs: Vec<Stateful<Div>>) -> Div {
    div().flex().mb(px(10.0)).children(tabs)
}

/// Wraps content in Tabby's `.content-box`.
///
/// The width is definite: with `w_full` and a maximum, the page was measured at the full width,
/// so descriptions that wrap at 600 px were not counted and the last rows fell below the scroll
/// range.
///
/// The box is a card on the UI theme's surface, as the brief maps it; the padding sits outside
/// the 600 px of content.
pub(crate) fn content_box(content: impl IntoElement, theme: Theme) -> Div {
    div()
        .flex_none()
        .w(px(CONTENT_WIDTH + 2.0 * CARD_PADDING))
        .max_w_full()
        .mb_3()
        .p(px(CARD_PADDING))
        .rounded(px(6.0))
        .bg(crate::chrome::surface(theme.panel, &theme))
        .child(content)
        .children(crate::layout_probe::probe("settings-card", CARD_PADDING))
}

/// Erases a builder's concrete type for lists of mixed rows.
pub(crate) fn any(element: impl IntoElement) -> AnyElement {
    element.into_any_element()
}
