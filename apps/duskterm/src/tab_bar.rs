//! The tab bar, on any side of the window.

use crate::workspace::{Tab, Workspace};
use crate::{chrome, icons};
use dt_config::TabsLocation;
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use dt_render::FONT_FAMILY;
use dt_ui::tabs::TabId;
use gpui::{
    App, AppContext, Context, Div, FontWeight, InteractiveElement, IntoElement, MouseButton,
    ParentElement, Render, SharedString, Stateful, StatefulInteractiveElement, Styled, Window,
    canvas, div, font, prelude::FluentBuilder, px, rgb, svg,
};

/// Tab bar height and tab width, as Tabby at spaciness 1.
const BAR_HEIGHT: f32 = 38.0;
const BAR_WIDTH: f32 = 200.0;
const TAB_WIDTH: f32 = 200.0;

/// Payload of a tab being dragged.
#[derive(Clone)]
struct DraggedTab {
    id: TabId,
    title: SharedString,
    /// Surface and text of the UI theme.
    colors: (u32, u32),
}

impl Render for DraggedTab {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div()
            .px_2()
            .py_1()
            .bg(rgb(self.colors.0))
            .text_color(rgb(self.colors.1))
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

/// The title rules of the title-control module, when it is on.
#[cfg(feature = "title-control")]
pub(crate) type TitleRules = Option<dt_mod_title_control::Rules>;
#[cfg(not(feature = "title-control"))]
pub(crate) type TitleRules = Option<()>;

#[cfg_attr(
    not(feature = "title-control"),
    allow(clippy::trivially_copy_pass_by_ref)
)]
fn tab_title(tab: &Tab, rules: &TitleRules, cx: &App) -> SharedString {
    if let Some(title) = &tab.custom_title {
        return title.clone().into();
    }
    let title = tab
        .tree
        .focused()
        .and_then(|id| tab.tree.get(id))
        .map_or_else(
            || "DuskTerm".to_owned(),
            |slot| slot.pane.read(cx).title().to_owned(),
        );
    apply_title_rules(title, rules)
}

/// A pane title as shown on a tab or a pane bar: the title-control rules apply when on.
#[cfg_attr(
    not(feature = "title-control"),
    allow(clippy::trivially_copy_pass_by_ref)
)]
pub(crate) fn apply_title_rules(title: String, rules: &TitleRules) -> SharedString {
    #[cfg(feature = "title-control")]
    if let Some(rules) = rules {
        return dt_mod_title_control::apply(&title, rules).into();
    }
    let _ = rules;
    title.into()
}

/// Toolbar button with a centered icon, as Tabby's `.btn-tab-bar`.
fn toolbar_button(
    id: &'static str,
    icon: &'static str,
    height: f32,
    theme: Theme,
) -> Stateful<Div> {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .px(px(12.0))
        .h(px(height))
        .cursor_pointer()
        .hover(|style| style.bg(chrome::hover_overlay()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .child(
            svg()
                .path(icon)
                .size(px(16.0))
                .text_color(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.75)),
        )
}

impl Workspace {
    #[allow(clippy::too_many_lines, reason = "one declarative element tree")]
    pub(crate) fn render_tab_bar(
        &self,
        location: TabsLocation,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement + use<> {
        let vertical = matches!(location, TabsLocation::Left | TabsLocation::Right);
        let theme = self.theme;
        let active = self.tabs.active_id();
        let flex = self.config_flex_tabs();
        let hide_index = self.hide_tab_index();
        // Tabby's spaciness scales the bar height, side tab width and index column.
        let spaciness = self.config.appearance.spaciness;
        let (bar_height, bar_width) = (BAR_HEIGHT * spaciness, BAR_WIDTH * spaciness);
        let terminal = &self.config.terminal;
        let (hide_close, hide_options, show_icon) = (
            terminal.hide_close_button,
            terminal.hide_tab_options_button,
            terminal.show_tab_profile_icon,
        );
        let mut tabs = div().id("tabs").flex().min_w_0().min_h_0();
        tabs = if vertical {
            tabs.flex_col().w_full().flex_shrink().overflow_y_scroll()
        } else {
            tabs.flex_row().h_full().flex_shrink().overflow_x_scroll()
        };
        let settings_selected = self.settings_selected && self.settings_open();
        let rules = self.title_rules();
        // While a pane is dragged the bar and its tabs record where they are, for the drop.
        let dragging = self.pane_dragging();
        let drop_target = self.pane_drop_target();
        let geometry = self.drop_bar.clone();
        if dragging || geometry.borrow().bar.is_some() {
            *geometry.borrow_mut() = crate::pane_bar::BarGeometry::default();
        }
        let primary = gpui::Hsla::from(rgb(theme.primary));
        let drop_mark = move |probe: &'static str| {
            div()
                .absolute()
                .top_0()
                .left_0()
                .size_full()
                .bg(primary.opacity(0.25))
                .border_2()
                .border_color(primary)
                .children(crate::layout_probe::probe(probe, 0.0))
        };
        for (position, (id, tab)) in self.tabs.iter().enumerate() {
            let selected = active == Some(id) && !settings_selected;
            let title = tab_title(tab, &rules, cx);
            let dragged = DraggedTab {
                id,
                title: title.clone(),
                colors: (theme.panel, theme.foreground),
            };
            let color = tab.color.as_deref().and_then(parse_color);
            let mut item = div()
                .id(("tab", id))
                .group("tab")
                .relative()
                .flex()
                .flex_row()
                .items_center()
                .px(px(10.0))
                .h(px(bar_height))
                .min_w_0()
                .overflow_hidden()
                .cursor_pointer()
                .text_color(rgb(if selected {
                    theme.foreground
                } else {
                    theme.chrome_text
                }))
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        this.tabs.activate(id);
                        this.select_settings(false, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Middle,
                    cx.listener(move |this, _, window, cx| this.close_tab(id, window, cx)),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, event: &gpui::MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.open_tab_menu(id, event.position, cx);
                    }),
                )
                .children(crate::layout_probe::probe("tab", 0.0))
                .children(dragging.then(|| {
                    let geometry = geometry.clone();
                    canvas(
                        move |bounds, _, _| geometry.borrow_mut().tabs.push((id, bounds)),
                        |_, (), _, _| (),
                    )
                    .absolute()
                    .top_0()
                    .left_0()
                    .size_full()
                }))
                .children(
                    (drop_target == Some(crate::pane_bar::DropTarget::Tab(id)))
                        .then(|| drop_mark("tab-drop")),
                )
                .on_drag(dragged, |tab, _, _, cx| cx.new(|_| tab.clone()))
                .on_drop(cx.listener(move |this, tab: &DraggedTab, _, cx| {
                    this.tabs.move_to(tab.id, position);
                    cx.notify();
                }));
            item = if vertical {
                item.w_full().flex_none()
            } else if flex {
                item.flex_grow()
                    .flex_shrink()
                    .flex_basis(px(0.0))
                    .min_w(px(80.0))
            } else {
                item.flex_shrink()
                    .flex_basis(px(TAB_WIDTH))
                    .w(px(TAB_WIDTH))
            };
            if selected {
                item = item
                    .bg(crate::chrome::surface(theme.active_tab(), &theme))
                    .child(
                        // Tabby's current-tab indicator: 2 px on the top edge.
                        div()
                            .absolute()
                            .top_0()
                            .left_0()
                            .when(vertical, |bar| bar.bottom_0().w(px(2.0)))
                            .when(!vertical, |bar| bar.right_0().h(px(2.0)))
                            .bg(rgb(theme.primary)),
                    );
            }
            if let Some(color) = color {
                item = item.child(
                    div()
                        .absolute()
                        .left_0()
                        .right_0()
                        .bottom_0()
                        .h(px(3.0))
                        .bg(rgb(color)),
                );
            }
            if !hide_index {
                item = item.child(
                    div()
                        .flex_none()
                        .w(px(22.0 * spaciness))
                        .text_color(gpui::Hsla::from(rgb(theme.foreground)).opacity(0.4))
                        .font_weight(FontWeight::BOLD)
                        .child(SharedString::from((position + 1).to_string())),
                );
            }
            // Tabby's profile icon, colored as the tab.
            let icon = show_icon
                .then(|| self.tab_icon(tab, cx))
                .flatten()
                .map(|path| {
                    svg()
                        .path(path)
                        .flex_none()
                        .mr(px(6.0))
                        .size(px(14.0))
                        .text_color(rgb(color.unwrap_or(theme.foreground)))
                });
            let options = (!hide_options).then(|| {
                div()
                    .id(("tab-options", id))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(26.0))
                    .rounded(px(4.0))
                    .opacity(0.0)
                    .group_hover("tab", |style| style.opacity(1.0))
                    .hover(|style| style.bg(rgb(theme.chrome)))
                    .child(
                        svg()
                            .path(icons::DOTS_HORIZONTAL)
                            .size(px(16.0))
                            .text_color(rgb(theme.foreground)),
                    )
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, event: &gpui::ClickEvent, _, cx| {
                        this.open_tab_menu(id, event.position(), cx);
                    }))
            });
            let close = (!hide_close).then(|| {
                div()
                    .id(("tab-close", id))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(26.0))
                    .rounded(px(4.0))
                    .text_size(px(20.0))
                    .text_color(rgb(theme.foreground))
                    .opacity(0.0)
                    .group_hover("tab", |style| style.opacity(1.0))
                    .hover(|style| style.bg(rgb(theme.chrome)))
                    .child("×")
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(
                        cx.listener(move |this, _, window, cx| this.close_tab(id, window, cx)),
                    )
            });
            tabs = tabs.child(
                item.children(icon)
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .overflow_hidden()
                            .whitespace_nowrap()
                            .text_ellipsis()
                            .child(title),
                    )
                    .children(options)
                    .children(close),
            );
        }
        if self.settings_open() {
            tabs = tabs.child(self.render_settings_tab(vertical, flex, settings_selected, cx));
        }
        let new_tab = toolbar_button("new-tab", icons::PLUS, bar_height, theme)
            .on_click(cx.listener(|this, _, window, cx| this.run_action("new-tab", window, cx)));
        // Tabby's profiles button: the selector of profiles and connections.
        let profiles = toolbar_button("open-profiles", icons::PROFILES, bar_height, theme)
            .on_click(
                cx.listener(|this, _, window, cx| this.run_action("profile-selector", window, cx)),
            );
        // Tabby shows the transfers button next to "+" only while transfers run.
        #[cfg(feature = "sftp")]
        let transfers = self.transfers_running().then(|| {
            toolbar_button("transfers", icons::TRANSFERS, bar_height, theme)
                .gap_1()
                .text_color(rgb(theme.foreground))
                .child(self.transfers_progress())
                .on_click(cx.listener(|this, _, window, cx| this.open_transfers(window, cx)))
        });
        #[cfg(not(feature = "sftp"))]
        let transfers: Option<Stateful<Div>> = None;
        let settings = toolbar_button("open-settings", icons::SETTINGS, bar_height, theme)
            .on_click(cx.listener(|this, _, window, cx| this.run_action("settings", window, cx)));
        let client_drawn = chrome::client_drawn(window);
        // Side tabs leave the window controls to the title bar, as Tabby.
        let controls = (client_drawn && !vertical).then(|| chrome::window_controls(window, theme));
        let mut bar = div()
            .id("tab-bar")
            .relative()
            .flex()
            .flex_none()
            .bg(crate::chrome::surface(theme.chrome, &theme))
            .font(font(FONT_FAMILY))
            .text_size(px(13.0));
        if vertical {
            bar = bar
                .flex_col()
                .w(px(bar_width))
                .h_full()
                .child(tabs)
                .child(new_tab.w_full())
                .child(profiles.w_full())
                .child(div().flex_1())
                .child(settings.w_full());
        } else {
            // A pane dragged over the bar must not start a window move (Windows' caption).
            let area = move |id| {
                if dragging {
                    chrome::plain_area(id)
                } else {
                    chrome::drag_area(id)
                }
            };
            let drag = area("tab-bar-drag")
                .when(client_drawn, |area| area.min_w(px(chrome::DRAG_MIN_WIDTH)));
            // The bar's ends are inset by the terminal padding, so the first tab lines up with
            // the prompt below it. Tabby's bar has no such inset outside macOS; the ends still
            // move the window, as the rest of the empty bar does.
            let inset = self.config.terminal.padding;
            // `drag_area` grows from a zero basis: the ends keep a fixed one.
            let edge = |id| area(id).flex_none().flex_basis(px(inset)).w(px(inset));
            // The window controls sit flush in their corner and the insets only frame the tabs
            // and the gear (`chrome::bar_slots`).
            let side = controls.is_some().then(chrome::controls_side);
            let mut content = Some(
                div()
                    .flex()
                    .flex_row()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .child(tabs)
                    .child(new_tab)
                    .child(profiles)
                    .children(transfers)
                    .child(drag)
                    .child(settings),
            );
            let mut controls = controls;
            let mut starts = true;
            bar = bar.flex_row().h(px(bar_height)).w_full();
            for slot in chrome::bar_slots(side) {
                bar = match slot {
                    chrome::Slot::Controls => bar.children(controls.take()),
                    chrome::Slot::Content => bar.children(content.take()),
                    chrome::Slot::Inset => {
                        let id = if std::mem::take(&mut starts) {
                            "tab-bar-start"
                        } else {
                            "tab-bar-end"
                        };
                        bar.child(edge(id))
                    }
                };
            }
        }
        if dragging {
            bar = bar.child(
                canvas(
                    move |bounds, _, _| geometry.borrow_mut().bar = Some(bounds),
                    |_, (), _, _| (),
                )
                .absolute()
                .top_0()
                .left_0()
                .size_full(),
            );
        }
        if drop_target == Some(crate::pane_bar::DropTarget::TabBar) {
            bar = bar.child(drop_mark("tab-bar-drop"));
        }
        bar
    }
}

impl Workspace {
    /// The settings tab, after the terminal tabs as Tabby opens it.
    fn render_settings_tab(
        &self,
        vertical: bool,
        flex: bool,
        selected: bool,
        cx: &mut Context<Self>,
    ) -> Stateful<Div> {
        let theme = self.theme;
        let mut item = div()
            .id("settings-tab")
            .group("tab")
            .relative()
            .flex()
            .flex_row()
            .items_center()
            .gap(px(8.0))
            .px(px(10.0))
            .h(px(BAR_HEIGHT * self.config.appearance.spaciness))
            .min_w_0()
            .overflow_hidden()
            .cursor_pointer()
            .text_color(rgb(if selected {
                theme.foreground
            } else {
                theme.chrome_text
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.select_settings(true, window, cx);
                }),
            )
            .on_mouse_down(
                MouseButton::Middle,
                cx.listener(|this, _, window, cx| this.close_settings(window, cx)),
            );
        item = if vertical {
            item.w_full().flex_none()
        } else if flex {
            item.flex_grow()
                .flex_shrink()
                .flex_basis(px(0.0))
                .min_w(px(80.0))
        } else {
            item.flex_shrink()
                .flex_basis(px(TAB_WIDTH))
                .w(px(TAB_WIDTH))
        };
        if selected {
            item = item
                .bg(crate::chrome::surface(theme.active_tab(), &theme))
                .child(
                    div()
                        .absolute()
                        .top_0()
                        .left_0()
                        .when(vertical, |bar| bar.bottom_0().w(px(2.0)))
                        .when(!vertical, |bar| bar.right_0().h(px(2.0)))
                        .bg(rgb(theme.primary)),
                );
        }
        item.child(
            svg()
                .path(icons::SETTINGS)
                .flex_none()
                .size(px(14.0))
                .text_color(rgb(theme.foreground)),
        )
        .child(
            div()
                .flex_1()
                .min_w_0()
                .overflow_hidden()
                .whitespace_nowrap()
                .text_ellipsis()
                .child(tr("Settings")),
        )
        .child(
            div()
                .id("settings-tab-close")
                .flex()
                .flex_none()
                .items_center()
                .justify_center()
                .size(px(26.0))
                .rounded(px(4.0))
                .text_size(px(20.0))
                .text_color(rgb(theme.foreground))
                .opacity(0.0)
                .group_hover("tab", |style| style.opacity(1.0))
                .hover(|style| style.bg(rgb(theme.chrome)))
                .child("×")
                .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                .on_click(cx.listener(|this, _, window, cx| this.close_settings(window, cx))),
        )
    }
}
