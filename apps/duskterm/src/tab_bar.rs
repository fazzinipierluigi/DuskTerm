//! The tab bar, on any side of the window.

use crate::workspace::{Tab, Workspace};
use dt_config::TabsLocation;
use dt_render::FONT_FAMILY;
use dt_ui::tabs::TabId;
use gpui::{
    App, AppContext, Context, InteractiveElement, IntoElement, MouseButton, ParentElement, Render,
    SharedString, StatefulInteractiveElement, Styled, Window, div, font, px, rgb,
};

const BAR_HEIGHT: f32 = 34.0;
const BAR_WIDTH: f32 = 190.0;
const TAB_WIDTH: f32 = 190.0;

/// Payload of a tab being dragged.
#[derive(Clone)]
struct DraggedTab {
    id: TabId,
    title: SharedString,
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .bg(rgb(0x2a_2438))
            .text_color(rgb(0xff_ffff))
            .text_size(px(13.0))
            .child(self.title.clone())
    }
}

fn parse_color(text: &str) -> Option<u32> {
    let hex = text.trim().strip_prefix('#')?;
    (hex.len() == 6)
        .then(|| u32::from_str_radix(hex, 16).ok())
        .flatten()
}

fn tab_title(tab: &Tab, cx: &App) -> SharedString {
    if let Some(title) = &tab.custom_title {
        return title.clone().into();
    }
    tab.tree
        .focused()
        .and_then(|id| tab.tree.get(id))
        .map_or_else(
            || "DuskTerm".into(),
            |slot| slot.pane.read(cx).title().to_owned().into(),
        )
}

impl Workspace {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(crate) fn render_tab_bar(
        &self,
        location: TabsLocation,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let vertical = matches!(location, TabsLocation::Left | TabsLocation::Right);
        let theme = self.theme;
        let active = self.tabs.active_id();
        let flex = self.config_flex_tabs();
        let mut bar = div()
            .id("tab-bar")
            .flex()
            .flex_none()
            .bg(rgb(theme.panel))
            .font(font(FONT_FAMILY))
            .text_size(px(13.0));
        bar = if vertical {
            bar.flex_col().w(px(BAR_WIDTH)).h_full().overflow_y_scroll()
        } else {
            bar.flex_row()
                .h(px(BAR_HEIGHT))
                .w_full()
                .overflow_x_scroll()
        };
        for (position, (id, tab)) in self.tabs.iter().enumerate() {
            let selected = active == Some(id);
            let title = tab_title(tab, cx);
            let dragged = DraggedTab {
                id,
                title: title.clone(),
            };
            let accent = tab
                .color
                .as_deref()
                .and_then(parse_color)
                .unwrap_or(theme.accent);
            let mut item = div()
                .id(("tab", id))
                .group("tab")
                .flex()
                .flex_row()
                .items_center()
                .gap_2()
                .px_3()
                .h(px(BAR_HEIGHT))
                .flex_none()
                .overflow_hidden()
                .cursor_pointer()
                .text_color(rgb(if selected {
                    theme.foreground
                } else {
                    theme.muted
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        this.tabs.activate(id);
                        this.after_change(window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.close_tab(id, window, cx)),
                )
                .on_drag(dragged, |tab, _, _, cx| cx.new(|_| tab.clone()))
                .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                    this.tabs.move_to(tab.id, position);
                    cx.notify();
                }));
            item = if vertical {
                item.w_full()
            } else if flex {
                item.flex_1().min_w(px(80.0))
            } else {
                item.w(px(TAB_WIDTH))
            };
            if selected {
                item = item.bg(rgb(theme.background));
                item = if vertical {
                    item.border_l_2()
                } else {
                    item.border_b_2()
                };
                item = item.border_color(rgb(accent));
            }
            bar = bar.child(
                item.child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .overflow_hidden()
                        .whitespace_nowrap()
                        .child(title),
                )
                .child(
                    div()
                        .id(("tab-close", id))
                        .flex_none()
                        .px_1()
                        .text_color(rgb(theme.muted))
                        .child("×")
                        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                        .on_click(
                            cx.listener(move |this, _, window, cx| this.close_tab(id, window, cx)),
                        ),
                ),
            );
        }
        bar.child(
            div()
                .id("new-tab")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .w(px(BAR_HEIGHT))
                .h(px(BAR_HEIGHT))
                .cursor_pointer()
                .text_color(rgb(theme.muted))
                .child("+")
                .on_click(
                    cx.listener(|this, _, window, cx| this.run_action("new-tab", window, cx)),
                ),
        )
    }
}
