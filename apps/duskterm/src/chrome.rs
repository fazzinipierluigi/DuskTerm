//! Client-side window chrome, laid out like Tabby's "thin" frame: drag area, window controls
//! and resize borders. Used when the compositor does not draw decorations, as on GNOME Wayland.

use crate::icons;
use dt_core::theme::Theme;
use gpui::{
    AnyElement, CursorStyle, Decorations, InteractiveElement, IntoElement, MouseButton,
    ParentElement, ResizeEdge, StatefulInteractiveElement, Styled, Tiling, Window, black, div, px,
    rgb, svg,
};
use std::sync::atomic::{AtomicBool, Ordering};

/// Width of the invisible resize strip along each edge.
pub const RESIZE_BORDER: f32 = 5.0;
/// Side of the square resize handle in each corner.
const RESIZE_CORNER: f32 = 10.0;
/// Width of a window control button, as Tabby.
const CONTROL_WIDTH: f32 = 40.0;
/// Minimum width of the drag area, as Tabby's persistent spacer.
pub const DRAG_MIN_WIDTH: f32 = 138.0;
/// Height of the title bar shown when tabs are on a side, as Tabby.
pub const TITLE_BAR_HEIGHT: f32 = 30.0;

/// Hover overlay of toolbar and window buttons: Tabby's `rgba(0, 0, 0, .125)`.
pub fn hover_overlay() -> gpui::Hsla {
    black().opacity(0.125)
}

/// Whether the app draws the chrome itself.
pub fn client_drawn(window: &Window) -> bool {
    matches!(window.window_decorations(), Decorations::Client { .. })
}

/// The edges that can resize the window. Tiled or maximized sides cannot.
#[must_use]
pub fn resize_edges(tiling: Tiling, maximized: bool) -> Vec<ResizeEdge> {
    if maximized {
        return Vec::new();
    }
    let free = |edge: ResizeEdge| match edge {
        ResizeEdge::Top => !tiling.top,
        ResizeEdge::Bottom => !tiling.bottom,
        ResizeEdge::Left => !tiling.left,
        ResizeEdge::Right => !tiling.right,
        ResizeEdge::TopLeft => !tiling.top && !tiling.left,
        ResizeEdge::TopRight => !tiling.top && !tiling.right,
        ResizeEdge::BottomLeft => !tiling.bottom && !tiling.left,
        ResizeEdge::BottomRight => !tiling.bottom && !tiling.right,
    };
    [
        ResizeEdge::Top,
        ResizeEdge::Bottom,
        ResizeEdge::Left,
        ResizeEdge::Right,
        ResizeEdge::TopLeft,
        ResizeEdge::TopRight,
        ResizeEdge::BottomLeft,
        ResizeEdge::BottomRight,
    ]
    .into_iter()
    .filter(|edge| free(*edge))
    .collect()
}

fn cursor(edge: ResizeEdge) -> CursorStyle {
    match edge {
        ResizeEdge::Top | ResizeEdge::Bottom => CursorStyle::ResizeUpDown,
        ResizeEdge::Left | ResizeEdge::Right => CursorStyle::ResizeLeftRight,
        ResizeEdge::TopLeft | ResizeEdge::BottomRight => CursorStyle::ResizeUpLeftDownRight,
        ResizeEdge::TopRight | ResizeEdge::BottomLeft => CursorStyle::ResizeUpRightDownLeft,
    }
}

/// Invisible strips on the window edges that start an interactive resize.
pub fn resize_handles(window: &Window) -> Vec<AnyElement> {
    let Decorations::Client { tiling } = window.window_decorations() else {
        return Vec::new();
    };
    let (edge_size, corner) = (px(RESIZE_BORDER), px(RESIZE_CORNER));
    resize_edges(tiling, window.is_maximized())
        .into_iter()
        .map(|edge| {
            let handle = div()
                .id(("resize", edge as usize))
                .absolute()
                .cursor(cursor(edge))
                .on_mouse_down(MouseButton::Left, move |_, window, cx| {
                    cx.stop_propagation();
                    window.start_window_resize(edge);
                });
            let handle = match edge {
                ResizeEdge::Top => handle.top_0().left(corner).right(corner).h(edge_size),
                ResizeEdge::Bottom => handle.bottom_0().left(corner).right(corner).h(edge_size),
                ResizeEdge::Left => handle.left_0().top(corner).bottom(corner).w(edge_size),
                ResizeEdge::Right => handle.right_0().top(corner).bottom(corner).w(edge_size),
                ResizeEdge::TopLeft => handle.top_0().left_0().size(corner),
                ResizeEdge::TopRight => handle.top_0().right_0().size(corner),
                ResizeEdge::BottomLeft => handle.bottom_0().left_0().size(corner),
                ResizeEdge::BottomRight => handle.bottom_0().right_0().size(corner),
            };
            handle.into_any_element()
        })
        .collect()
}

/// A press on the drag area that may still become a window move.
static MOVE_PENDING: AtomicBool = AtomicBool::new(false);

/// Empty bar space: drag moves the window, double click maximizes, right click opens the
/// compositor's window menu. The move starts on the first motion, as GTK does, so the
/// compositor does not take the pointer before a double click completes.
pub fn drag_area(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div()
        .id(id)
        .flex_1()
        .h_full()
        .on_mouse_down(MouseButton::Left, |event, window, _| {
            let double = event.click_count >= 2;
            MOVE_PENDING.store(!double, Ordering::Relaxed);
            if double {
                window.zoom_window();
            }
        })
        .on_mouse_move(|event, window, _| {
            if event.pressed_button == Some(MouseButton::Left)
                && MOVE_PENDING.swap(false, Ordering::Relaxed)
            {
                window.start_window_move();
            }
        })
        .on_mouse_up(MouseButton::Left, |_, _, _| {
            MOVE_PENDING.store(false, Ordering::Relaxed);
        })
        .on_mouse_down(MouseButton::Right, |event, window, _| {
            window.show_window_menu(event.position);
        })
}

fn control(
    id: &'static str,
    icon: &'static str,
    theme: Theme,
    action: fn(&mut Window),
) -> AnyElement {
    div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(CONTROL_WIDTH))
        .h_full()
        .cursor_pointer()
        .hover(|style| style.bg(hover_overlay()))
        .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
        .on_click(move |_, window, _| action(window))
        .child(
            svg()
                .path(icon)
                .size(px(10.0))
                .text_color(rgb(theme.foreground)),
        )
        .into_any_element()
}

/// Minimize, maximize or restore, and close, as far as the platform offers them.
/// A background color with the window's opacity, as Tabby's window opacity.
#[must_use]
pub fn surface(color: u32, theme: &Theme) -> gpui::Hsla {
    gpui::Hsla::from(gpui::rgb(color)).opacity(f32::from(theme.alpha) / 255.0)
}

pub fn window_controls(window: &Window, theme: Theme) -> AnyElement {
    let offered = window.window_controls();
    let maximize_icon = if window.is_maximized() {
        icons::RESTORE
    } else {
        icons::MAXIMIZE
    };
    div()
        .flex()
        .flex_none()
        .h_full()
        .pl(px(10.0))
        .children(offered.minimize.then(|| {
            control("window-minimize", icons::MINIMIZE, theme, |window| {
                window.minimize_window();
            })
        }))
        .children(offered.maximize.then(|| {
            control("window-maximize", maximize_icon, theme, |window| {
                window.zoom_window();
            })
        }))
        .child(control(
            "window-close",
            icons::CLOSE,
            theme,
            Window::remove_window,
        ))
        .into_any_element()
}

/// Title bar shown above side tabs, as Tabby's: title, drag area and window controls.
pub fn title_bar(window: &Window, theme: Theme) -> AnyElement {
    div()
        .flex()
        .flex_row()
        .flex_none()
        .w_full()
        .h(px(TITLE_BAR_HEIGHT))
        .bg(rgb(theme.chrome))
        .text_color(rgb(theme.foreground))
        .text_size(px(13.0))
        .child(
            drag_area("title-drag")
                .flex()
                .items_center()
                .pl(px(15.0))
                .child("DuskTerm"),
        )
        .child(window_controls(window, theme))
        .into_any_element()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn floating_window_resizes_from_every_edge() {
        assert_eq!(resize_edges(Tiling::default(), false).len(), 8);
    }

    #[test]
    fn maximized_window_does_not_resize() {
        assert_eq!(resize_edges(Tiling::default(), true), Vec::new());
    }

    #[test]
    fn tiled_sides_do_not_resize() {
        let tiling = Tiling {
            left: true,
            top: true,
            ..Tiling::default()
        };
        let edges = resize_edges(tiling, false);
        assert_eq!(
            edges,
            vec![
                ResizeEdge::Bottom,
                ResizeEdge::Right,
                ResizeEdge::BottomRight
            ]
        );
    }
}
