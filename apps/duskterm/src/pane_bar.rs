//! The header bar on top of each pane (owner, 2026-11-27): the pane title, then split right,
//! split down, maximize or restore, and close. The bar itself is the handle that later moves the
//! pane: a press on it focuses the pane through [`Workspace::on_pane_bar_down`] and a drag past
//! a few pixels moves it. Over another pane of the tab the drop zone under the pointer is
//! highlighted: near an edge the pane docks on that side, at the center the two swap. Escape
//! cancels. The pane's terminal moves as it is, PTY and scrollback included; in a tmux control
//! tab the drop asks tmux (`move-pane`, `swap-pane`), whose layout then rebuilds the tab.
//!
//! The drag costs nothing until a press on a bar: [`PaneDrag`] lives in the workspace only
//! while the button is held, with no timer.

use crate::icons;
use crate::tab_bar::{TitleRules, apply_title_rules};
use crate::workspace::{Tab, Workspace};
use dt_config::PaneHeader;
use dt_render::FONT_FAMILY;
use dt_ui::split::{Direction, DropZone, PaneId, Rect, drop_zone};
use dt_ui::tabs::TabId;
use gpui::{
    AnyElement, Bounds, Context, InteractiveElement, IntoElement, MouseButton, MouseDownEvent,
    MouseMoveEvent, ParentElement, Pixels, Point, SharedString, StatefulInteractiveElement, Styled,
    Window, div, font, px, relative, rgb, svg,
};

/// Bar height in pixels: a line of 12 px text with room for 20 px buttons, small enough for
/// two stacked panes in Tabby's 300 px minimum window.
pub(crate) const BAR_HEIGHT: f32 = 24.0;
const BUTTON_SIZE: f32 = 20.0;
const ICON_SIZE: f32 = 14.0;
/// The title keeps this much room, an ellipsis at least, before the buttons.
const TITLE_MIN_WIDTH: f32 = 24.0;

/// How far the pointer travels, in pixels, before a press on a bar becomes a drag.
const DRAG_THRESHOLD: f32 = 4.0;

/// Where a dragged pane lands if released now. Only panes of its own tab so far; the tab bar,
/// another tab and the outside of the window join here.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DropTarget {
    /// A zone of another pane of the same tab.
    Pane { pane: PaneId, zone: DropZone },
}

/// A press on a pane's bar, held. It moves the pane once the pointer leaves the threshold.
#[derive(Clone, Copy, Debug)]
pub(crate) struct PaneDrag {
    tab: TabId,
    pane: PaneId,
    origin: Point<Pixels>,
    moving: bool,
    target: Option<DropTarget>,
}

/// The target under the pointer at `point` (window pixels) over the tab area `content`, whose
/// visible panes are `layout`. The dragged pane itself is no target.
pub(crate) fn target_at(
    layout: &[(PaneId, Rect)],
    dragged: PaneId,
    content: Bounds<Pixels>,
    point: Point<Pixels>,
) -> Option<DropTarget> {
    let (width, height) = (
        f32::from(content.size.width),
        f32::from(content.size.height),
    );
    if width <= 0.0 || height <= 0.0 || !content.contains(&point) {
        return None;
    }
    let x = f32::from(point.x - content.origin.x) / width;
    let y = f32::from(point.y - content.origin.y) / height;
    let (pane, rect) = layout.iter().find(|(_, rect)| {
        x >= rect.x && x < rect.x + rect.w && y >= rect.y && y < rect.y + rect.h
    })?;
    if *pane == dragged || rect.w <= 0.0 || rect.h <= 0.0 {
        return None;
    }
    let zone = drop_zone((x - rect.x) / rect.w, (y - rect.y) / rect.h);
    Some(DropTarget::Pane { pane: *pane, zone })
}

/// A button of the bar, in the order they are drawn.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum PaneBarAction {
    SplitRight,
    SplitDown,
    Maximize,
    Close,
}

const ACTIONS: [PaneBarAction; 4] = [
    PaneBarAction::SplitRight,
    PaneBarAction::SplitDown,
    PaneBarAction::Maximize,
    PaneBarAction::Close,
];

/// Whether panes show the bar in a tab of `panes` panes. A maximized pane keeps it, so the
/// restore button stays reachable.
pub(crate) const fn shown(mode: PaneHeader, panes: usize) -> bool {
    match mode {
        PaneHeader::Split => panes >= 2,
        PaneHeader::Always => true,
        PaneHeader::Never => false,
    }
}

/// The direction a split button splits in.
pub(crate) const fn split_direction(action: PaneBarAction) -> Option<Direction> {
    match action {
        PaneBarAction::SplitRight => Some(Direction::Right),
        PaneBarAction::SplitDown => Some(Direction::Down),
        PaneBarAction::Maximize | PaneBarAction::Close => None,
    }
}

/// The icon of a button; maximize shows restore while its pane is maximized.
pub(crate) const fn icon_of(action: PaneBarAction, maximized: bool) -> &'static str {
    match action {
        PaneBarAction::SplitRight => icons::SPLIT_RIGHT,
        PaneBarAction::SplitDown => icons::SPLIT_DOWN,
        PaneBarAction::Maximize if maximized => icons::PANE_RESTORE,
        PaneBarAction::Maximize => icons::PANE_MAXIMIZE,
        PaneBarAction::Close => icons::CLOSE,
    }
}

const fn element_id(action: PaneBarAction) -> &'static str {
    match action {
        PaneBarAction::SplitRight => "pane-bar-split-right",
        PaneBarAction::SplitDown => "pane-bar-split-down",
        PaneBarAction::Maximize => "pane-bar-maximize",
        PaneBarAction::Close => "pane-bar-close",
    }
}

/// The bar's title: the pane's title as the program set it, or the app name before it has one.
pub(crate) fn title(raw: &str) -> String {
    if raw.trim().is_empty() {
        "DuskTerm".to_owned()
    } else {
        raw.to_owned()
    }
}

/// Whether closing a pane asks first: as closing a tab, a pane with an open SSH connection asks
/// "Disconnect from the host?" when the SSH setting "Warn when closing active connections" is on.
#[cfg_attr(not(feature = "ssh"), allow(dead_code))]
pub(crate) const fn close_asks(warn_on_close: bool, live_ssh: bool) -> bool {
    warn_on_close && live_ssh
}

/// The tab bar's 2 px primary indicator, on the focused pane's bar.
fn focus_indicator(primary: u32) -> gpui::Div {
    div()
        .absolute()
        .top_0()
        .left_0()
        .right_0()
        .h(px(2.0))
        .bg(rgb(primary))
        .children(crate::layout_probe::probe("pane-bar-focused", 0.0))
}

/// What one pane's bar shows.
struct PaneBar {
    tab: TabId,
    pane: PaneId,
    title: SharedString,
    focused: bool,
    maximized: bool,
}

impl Workspace {
    /// The bar of pane `pane` of the active tab `tab`.
    #[cfg_attr(
        not(feature = "title-control"),
        allow(clippy::trivially_copy_pass_by_ref)
    )]
    pub(crate) fn pane_bar_of(
        &self,
        tab: &Tab,
        pane: PaneId,
        rules: &TitleRules,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let tab_id = self.tabs.active_id()?;
        let raw = title(tab.tree.get(pane)?.pane.read(cx).title());
        let bar = PaneBar {
            tab: tab_id,
            pane,
            title: apply_title_rules(raw, rules),
            focused: tab.tree.focused() == Some(pane),
            maximized: tab.tree.maximized() == Some(pane),
        };
        Some(self.render_pane_bar(bar, cx))
    }

    /// The header bar of one pane, on the chrome surface as the tab bar. The focused pane's bar
    /// carries the tab bar's 2 px primary indicator and full-strength title.
    fn render_pane_bar(&self, bar: PaneBar, cx: &mut Context<Self>) -> AnyElement {
        let theme = self.theme;
        let PaneBar {
            tab,
            pane,
            title,
            focused,
            maximized,
        } = bar;
        let mut row = div()
            .id(("pane-bar", pane))
            .absolute()
            .top_0()
            .left_0()
            .flex()
            .flex_row()
            .flex_none()
            .items_center()
            .h(px(BAR_HEIGHT))
            .w_full()
            .min_w_0()
            .pl(px(8.0))
            .pr(px(2.0))
            .gap(px(2.0))
            .overflow_hidden()
            .bg(crate::chrome::surface(theme.chrome, &theme))
            // The divider color under the bar, as between panes.
            .border_b_1()
            .border_color(rgb(theme.panel))
            .font(font(FONT_FAMILY))
            .text_size(px(12.0))
            .text_color(rgb(if focused {
                theme.foreground
            } else {
                theme.chrome_text
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, event, window, cx| {
                    cx.stop_propagation();
                    this.on_pane_bar_down(tab, pane, event, window, cx);
                }),
            );
        if focused {
            row = row.child(focus_indicator(theme.primary));
        }
        // In a narrow pane the buttons that do not fit wrap to a hidden second line, split right
        // first and close last: they are laid out right to left, close at the right edge.
        let mut buttons = div()
            .flex()
            .flex_row_reverse()
            .flex_wrap()
            .flex_shrink()
            .min_w_0()
            .h(px(BUTTON_SIZE))
            .gap(px(2.0))
            .overflow_hidden();
        for action in ACTIONS.into_iter().rev() {
            buttons = buttons.child(
                div()
                    .id((element_id(action), pane))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .size(px(BUTTON_SIZE))
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|style| style.bg(crate::chrome::hover_overlay()))
                    .child(
                        svg()
                            .path(icon_of(action, maximized))
                            .size(px(ICON_SIZE))
                            .text_color(rgb(theme.muted)),
                    )
                    .children(crate::layout_probe::probe(element_id(action), 0.0))
                    .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.on_pane_bar(tab, pane, action, window, cx);
                    })),
            );
        }
        row = row
            .child(
                div()
                    .flex_grow()
                    .flex_basis(px(0.0))
                    .min_w(px(TITLE_MIN_WIDTH))
                    .overflow_hidden()
                    .whitespace_nowrap()
                    .text_ellipsis()
                    .child(title)
                    .children(crate::layout_probe::probe("pane-bar-title", 0.0)),
            )
            .child(buttons);
        row.into_any_element()
    }

    /// A press on a pane's bar focuses that pane and holds it, ready to move.
    fn on_pane_bar_down(
        &mut self,
        tab: TabId,
        pane: PaneId,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.active_id() == Some(tab)
            && let Some(active) = self.tabs.active_mut()
        {
            active.tree.focus(pane);
            self.pane_drag = Some(PaneDrag {
                tab,
                pane,
                origin: event.position,
                moving: false,
                target: None,
            });
        }
        self.after_change(window, cx);
    }

    /// The pointer moved while a bar is held: past the threshold the pane is dragged, and the
    /// drop zone under the pointer is drawn again when it changes. Returns whether a bar is
    /// held, so the move is the drag's alone.
    pub(crate) fn on_pane_drag_move(
        &mut self,
        event: &MouseMoveEvent,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(mut drag) = self.pane_drag else {
            return false;
        };
        // The button went up where the window did not see it, or the tab changed under the
        // drag: it ends without a move.
        if !event.dragging() || self.tabs.active_id() != Some(drag.tab) {
            self.cancel_pane_drag(cx);
            return true;
        }
        if !drag.moving {
            let delta = event.position - drag.origin;
            let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
            if dx.hypot(dy) < DRAG_THRESHOLD {
                return true;
            }
            drag.moving = true;
            cx.notify();
        }
        let target = self.tabs.get(drag.tab).and_then(|tab| {
            target_at(
                &tab.tree.visible_layout(),
                drag.pane,
                self.content.get(),
                event.position,
            )
        });
        if target != drag.target {
            drag.target = target;
            cx.notify();
        }
        self.pane_drag = Some(drag);
        true
    }

    /// The button went up while a bar is held: a drag drops its pane on the zone under the
    /// pointer, a press without a drag was only a focus. Returns whether a bar was held.
    pub(crate) fn on_pane_drag_up(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.pane_drag.take() else {
            return false;
        };
        if !drag.moving {
            return true;
        }
        cx.notify();
        if let Some(DropTarget::Pane { pane, zone }) = drag.target {
            self.drop_pane(drag.tab, drag.pane, pane, zone, window, cx);
        }
        true
    }

    /// Escape, or a lost button: the drag ends and the layout stays.
    pub(crate) fn cancel_pane_drag(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(drag) = self.pane_drag.take() else {
            return false;
        };
        if drag.moving {
            cx.notify();
        }
        true
    }

    /// Pane `moved` of tab `tab` dropped on `zone` of pane `target`. The pane's slot moves in
    /// the tree, so its terminal, PTY and scrollback stay as they are.
    fn drop_pane(
        &mut self,
        tab: TabId,
        moved: PaneId,
        target: PaneId,
        zone: DropZone,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        #[cfg(feature = "tmux")]
        if self.tmux_move_pane(tab, moved, target, zone, cx) {
            return;
        }
        if let Some(tab) = self.tabs.get_mut(tab)
            && tab.tree.move_pane(moved, target, zone)
        {
            self.after_change(window, cx);
        }
    }

    /// The highlight of the drop zone under a dragged pane, over the tab area.
    pub(crate) fn render_drop_zone(&self) -> Option<AnyElement> {
        let drag = self.pane_drag.filter(|drag| drag.moving)?;
        let Some(DropTarget::Pane { pane, zone }) = drag.target else {
            return None;
        };
        let tab = self.tabs.get(drag.tab)?;
        let (_, rect) = tab
            .tree
            .visible_layout()
            .into_iter()
            .find(|(id, _)| *id == pane)?;
        let area = zone.area(rect);
        let primary = gpui::Hsla::from(rgb(self.theme.primary));
        Some(
            div()
                .absolute()
                .left(relative(area.x))
                .top(relative(area.y))
                .w(relative(area.w))
                .h(relative(area.h))
                .bg(primary.opacity(0.25))
                .border_2()
                .border_color(primary)
                .children(crate::layout_probe::probe("pane-drop-zone", 0.0))
                .into_any_element(),
        )
    }

    /// A button of a pane's bar acts on that pane, focused or not.
    pub(crate) fn on_pane_bar(
        &mut self,
        tab: TabId,
        pane: PaneId,
        action: PaneBarAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(direction) = split_direction(action) {
            self.split_pane(Some(pane), direction, window, cx);
            return;
        }
        match action {
            PaneBarAction::Maximize => {
                if let Some(tab) = self.tabs.get_mut(tab) {
                    tab.tree.maximize(pane);
                }
                self.after_change(window, cx);
            }
            PaneBarAction::Close => self.request_close_pane(tab, pane, window, cx),
            PaneBarAction::SplitRight | PaneBarAction::SplitDown => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{
        DropTarget, PaneBarAction, close_asks, icon_of, shown, split_direction, target_at, title,
    };
    use dt_config::PaneHeader;
    use dt_ui::split::{Direction, DropZone, Rect};
    use gpui::{Bounds, point, px, size};

    #[test]
    fn the_target_is_the_zone_of_the_pane_under_the_pointer() {
        // Two panes side by side in a 400x200 tab area at (10, 50).
        let layout = [
            (
                1,
                Rect {
                    x: 0.0,
                    y: 0.0,
                    w: 0.5,
                    h: 1.0,
                },
            ),
            (
                2,
                Rect {
                    x: 0.5,
                    y: 0.0,
                    w: 0.5,
                    h: 1.0,
                },
            ),
        ];
        let content = Bounds::new(point(px(10.0), px(50.0)), size(px(400.0), px(200.0)));
        let at = |x: f32, y: f32| target_at(&layout, 1, content, point(px(x), px(y)));
        assert_eq!(
            at(220.0, 150.0),
            Some(DropTarget::Pane {
                pane: 2,
                zone: DropZone::Edge(Direction::Left)
            })
        );
        assert_eq!(
            at(310.0, 150.0),
            Some(DropTarget::Pane {
                pane: 2,
                zone: DropZone::Center
            })
        );
        assert_eq!(
            at(310.0, 240.0),
            Some(DropTarget::Pane {
                pane: 2,
                zone: DropZone::Edge(Direction::Down)
            })
        );
        // Over the dragged pane itself, or outside the tab area, nothing.
        assert_eq!(at(100.0, 150.0), None);
        assert_eq!(at(310.0, 20.0), None);
    }

    #[test]
    fn the_bar_shows_with_two_panes_by_default() {
        assert!(!shown(PaneHeader::Split, 1));
        assert!(shown(PaneHeader::Split, 2));
        assert!(shown(PaneHeader::Split, 5));
        assert!(shown(PaneHeader::Always, 1));
        assert!(!shown(PaneHeader::Never, 3));
    }

    #[test]
    fn split_buttons_split_right_and_down() {
        assert_eq!(
            split_direction(PaneBarAction::SplitRight),
            Some(Direction::Right)
        );
        assert_eq!(
            split_direction(PaneBarAction::SplitDown),
            Some(Direction::Down)
        );
        assert_eq!(split_direction(PaneBarAction::Maximize), None);
        assert_eq!(split_direction(PaneBarAction::Close), None);
    }

    #[test]
    fn the_maximize_button_turns_into_restore() {
        assert_eq!(
            icon_of(PaneBarAction::Maximize, false),
            crate::icons::PANE_MAXIMIZE
        );
        assert_eq!(
            icon_of(PaneBarAction::Maximize, true),
            crate::icons::PANE_RESTORE
        );
        assert_eq!(icon_of(PaneBarAction::Close, false), crate::icons::CLOSE);
    }

    #[test]
    fn the_title_is_the_pane_title() {
        assert_eq!(title("vim notes.md"), "vim notes.md");
        assert_eq!(title("  "), "DuskTerm");
    }

    #[test]
    fn closing_asks_as_closing_a_connected_tab() {
        assert!(close_asks(true, true));
        assert!(!close_asks(true, false));
        assert!(!close_asks(false, true));
    }
}
