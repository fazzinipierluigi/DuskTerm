//! Client-side window chrome, laid out like Tabby's "thin" frame: drag area, window controls
//! and resize borders. Used when the compositor does not draw decorations, as on GNOME Wayland.

use crate::icons;
use dt_core::theme::Theme;
use gpui::{
    AnyElement, CursorStyle, Decorations, InteractiveElement, IntoElement, MouseButton,
    ParentElement, ResizeEdge, StatefulInteractiveElement, Styled, Tiling, Window,
    WindowControlArea, black, div, px, rgb, svg,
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
    if hit_test() {
        return Vec::new();
    }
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

/// The platform whose window-control conventions apply.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code, clippy::enum_variant_names)] // each build constructs only its own variant
pub(crate) enum Os {
    Windows,
    Linux,
    MacOs,
}

impl Os {
    pub(crate) const fn current() -> Self {
        if cfg!(target_os = "windows") {
            Self::Windows
        } else if cfg!(target_os = "macos") {
            Self::MacOs
        } else {
            Self::Linux
        }
    }
}

/// Whether the window opens without the system title bar. GPUI's Windows window keeps the
/// system caption and frame unless the title bar "appears transparent", whatever decorations
/// are asked for; Linux and macOS keep their own paths.
pub(crate) const fn hides_system_title_bar(os: Os) -> bool {
    matches!(os, Os::Windows)
}

/// How the drawn chrome moves, resizes and controls the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ChromeInput {
    /// Mouse handlers ask the compositor (`start_window_move`, `start_window_resize`).
    Pointer,
    /// The elements are hit-test areas (`WM_NCHITTEST`): the system moves the window from the
    /// drag area (with snap, double click and the system menu), runs the caption buttons
    /// (with snap layouts) and resizes from its invisible frame, so no strips are drawn.
    HitTest,
}

pub(crate) const fn chrome_input(os: Os) -> ChromeInput {
    match os {
        Os::Windows => ChromeInput::HitTest,
        Os::Linux | Os::MacOs => ChromeInput::Pointer,
    }
}

fn hit_test() -> bool {
    chrome_input(Os::current()) == ChromeInput::HitTest
}

/// The window corner holding the controls.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Side {
    Left,
    Right,
}

/// Button order, from the window's outer edge inwards on the left, and left to right on the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // the order is read by the macOS traffic lights and by tests
pub(crate) enum Order {
    MinMaxClose,
    CloseMinZoom,
}

/// Look of the buttons: Tabby's flat icons, or macOS round traffic lights.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Style {
    Flat,
    TrafficLights,
}

/// Where the window controls go, in which order and style: the right corner with flat buttons
/// on Windows and Linux, the left corner with traffic lights on macOS.
pub(crate) const fn controls_layout(os: Os) -> (Side, Order, Style) {
    match os {
        Os::Windows | Os::Linux => (Side::Right, Order::MinMaxClose, Style::Flat),
        Os::MacOs => (Side::Left, Order::CloseMinZoom, Style::TrafficLights),
    }
}

/// One part of a horizontal bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Slot {
    /// The window controls, flush to their corner.
    Controls,
    /// Padding that lines the content up with the terminal text.
    Inset,
    /// Tabs, buttons and the drag area.
    Content,
}

/// The bar's parts from left to right. The inset sits between the controls and the content, and
/// at the bar's other end, so the controls always touch the window corner.
pub(crate) fn bar_slots(controls: Option<Side>) -> Vec<Slot> {
    match controls {
        Some(Side::Left) => vec![Slot::Controls, Slot::Inset, Slot::Content, Slot::Inset],
        Some(Side::Right) => vec![Slot::Inset, Slot::Content, Slot::Inset, Slot::Controls],
        None => vec![Slot::Inset, Slot::Content, Slot::Inset],
    }
}

/// The horizontal span of each slot in a bar of `width`: the content takes what the controls
/// and the insets leave. A model of the flex layout, for tests.
#[cfg(test)]
pub(crate) fn slot_spans(
    slots: &[Slot],
    width: f32,
    controls: f32,
    inset: f32,
) -> Vec<(Slot, f32, f32)> {
    let fixed: f32 = slots
        .iter()
        .map(|slot| match slot {
            Slot::Controls => controls,
            Slot::Inset => inset,
            Slot::Content => 0.0,
        })
        .sum();
    let mut at = 0.0;
    slots
        .iter()
        .map(|&slot| {
            let size = match slot {
                Slot::Controls => controls,
                Slot::Inset => inset,
                Slot::Content => width - fixed,
            };
            at += size;
            (slot, at - size, at)
        })
        .collect()
}

/// The drag area's place while a pane is dragged: plain space that takes the pane's drop. On
/// Windows it is no caption then, so the system cannot start a window move from it.
pub fn plain_area(id: &'static str) -> gpui::Stateful<gpui::Div> {
    div().id(id).flex_1().h_full()
}

/// A press on the drag area that may still become a window move.
static MOVE_PENDING: AtomicBool = AtomicBool::new(false);

/// Empty bar space: drag moves the window, double click maximizes, right click opens the
/// compositor's window menu. The move starts on the first motion, as GTK does, so the
/// compositor does not take the pointer before a double click completes. On Windows the system
/// does all of it from a caption hit-test area (`ChromeInput::HitTest`).
pub fn drag_area(id: &'static str) -> gpui::Stateful<gpui::Div> {
    let area = div().id(id).flex_1().h_full();
    if hit_test() {
        // The system handles the press: a GPUI double click here would maximize twice.
        return area.window_control_area(WindowControlArea::Drag);
    }
    area.on_mouse_down(MouseButton::Left, |event, window, _| {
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
    area: WindowControlArea,
    action: fn(&mut Window),
) -> AnyElement {
    let button = div()
        .id(id)
        .flex()
        .flex_none()
        .items_center()
        .justify_center()
        .w(px(CONTROL_WIDTH))
        .h_full()
        .cursor_pointer()
        .hover(|style| style.bg(hover_overlay()));
    let button = if hit_test() {
        // A caption button: the system runs it on release, as its own buttons.
        button.window_control_area(area)
    } else {
        button
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, _| action(window))
    };
    button
        .child(
            svg()
                .path(icon)
                .size(px(10.0))
                .text_color(rgb(theme.foreground)),
        )
        .into_any_element()
}

/// A background color with the window's opacity, as Tabby's window opacity.
#[must_use]
pub fn surface(color: u32, theme: &Theme) -> gpui::Hsla {
    gpui::Hsla::from(gpui::rgb(color)).opacity(f32::from(theme.alpha) / 255.0)
}

/// The corner the controls occupy on this platform.
pub(crate) fn controls_side() -> Side {
    controls_layout(Os::current()).0
}

/// Minimize, maximize or restore, and close, as far as the platform offers them, in the order
/// and style of the platform.
pub fn window_controls(window: &Window, theme: Theme) -> AnyElement {
    let offered = window.window_controls();
    let (_, order, style) = controls_layout(Os::current());
    if style == Style::TrafficLights {
        return traffic_lights(offered, order);
    }
    let maximize_icon = if window.is_maximized() {
        icons::RESTORE
    } else {
        icons::MAXIMIZE
    };
    div()
        .flex()
        .flex_none()
        .h_full()
        .children(offered.minimize.then(|| {
            control(
                "window-minimize",
                icons::MINIMIZE,
                theme,
                WindowControlArea::Min,
                |window| {
                    window.minimize_window();
                },
            )
        }))
        .children(offered.maximize.then(|| {
            control(
                "window-maximize",
                maximize_icon,
                theme,
                WindowControlArea::Max,
                |window| {
                    window.zoom_window();
                },
            )
        }))
        .child(control(
            "window-close",
            icons::CLOSE,
            theme,
            WindowControlArea::Close,
            Window::remove_window,
        ))
        .into_any_element()
}

/// A macOS traffic light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)] // built on every platform, read by the macOS elements and by tests
pub(crate) enum Button {
    Close,
    Minimize,
    Zoom,
}

/// Data of one traffic light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(dead_code)]
pub(crate) struct Light {
    pub button: Button,
    pub id: &'static str,
    pub color: u32,
    pub glyph: &'static str,
}

/// Diameter of a traffic light.
#[allow(dead_code)]
pub(crate) const LIGHT_SIZE: f32 = 12.0;
/// Space between two traffic lights.
#[allow(dead_code)]
pub(crate) const LIGHT_GAP: f32 = 8.0;
/// Space between the window edge and the first traffic light.
#[allow(dead_code)]
pub(crate) const LIGHT_EDGE: f32 = 13.0;
/// Color of a light whose control the window does not offer.
#[allow(dead_code)]
pub(crate) const LIGHT_OFF: u32 = 0x4d_4d_4d;
/// Color of the glyph shown while the pointer is over the lights.
#[allow(dead_code)]
pub(crate) const LIGHT_GLYPH: u32 = 0x4c_00_00;

/// The traffic lights in `order`, with macOS colors and glyphs.
#[allow(dead_code)]
pub(crate) fn lights(order: Order) -> [Light; 3] {
    let close = Light {
        button: Button::Close,
        id: "window-close",
        color: 0xff_5f_57,
        glyph: "\u{d7}",
    };
    let minimize = Light {
        button: Button::Minimize,
        id: "window-minimize",
        color: 0xfe_bc_2e,
        glyph: "\u{2212}",
    };
    let zoom = Light {
        button: Button::Zoom,
        id: "window-maximize",
        color: 0x28_c8_40,
        glyph: "+",
    };
    match order {
        Order::CloseMinZoom => [close, minimize, zoom],
        Order::MinMaxClose => [minimize, zoom, close],
    }
}

/// macOS traffic lights are compiled for macOS only: other platforms never choose that style.
#[cfg(not(target_os = "macos"))]
fn traffic_lights(_offered: gpui::WindowControls, _order: Order) -> AnyElement {
    div().into_any_element()
}

/// Round close, minimize and zoom buttons. Their glyphs show together while the pointer is over
/// the group, as in macOS. A control the window does not offer is grey.
#[cfg(target_os = "macos")]
fn traffic_lights(offered: gpui::WindowControls, order: Order) -> AnyElement {
    let buttons = lights(order).map(|light| {
        let on = match light.button {
            Button::Close => true,
            Button::Minimize => offered.minimize,
            Button::Zoom => offered.maximize,
        };
        div()
            .id(light.id)
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .size(px(LIGHT_SIZE))
            .rounded_full()
            .bg(rgb(if on { light.color } else { LIGHT_OFF }))
            .cursor_pointer()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_click(move |_, window, _| {
                if on {
                    match light.button {
                        Button::Close => window.remove_window(),
                        Button::Minimize => window.minimize_window(),
                        Button::Zoom => window.zoom_window(),
                    }
                }
            })
            .child(
                div()
                    .text_size(px(9.0))
                    .text_color(rgb(LIGHT_GLYPH))
                    .opacity(0.0)
                    .group_hover("traffic-lights", |style| style.opacity(1.0))
                    .child(light.glyph),
            )
    });
    div()
        .group("traffic-lights")
        .flex()
        .flex_none()
        .items_center()
        .h_full()
        .pl(px(LIGHT_EDGE))
        .gap(px(LIGHT_GAP))
        .children(buttons)
        .into_any_element()
}

/// Title bar shown above side tabs, as Tabby's: title, drag area and window controls.
pub fn title_bar(window: &Window, theme: Theme) -> AnyElement {
    let title = drag_area("title-drag")
        .flex()
        .items_center()
        .pl(px(15.0))
        .child("DuskTerm");
    let controls = window_controls(window, theme);
    let bar = div()
        .flex()
        .flex_row()
        .flex_none()
        .w_full()
        .h(px(TITLE_BAR_HEIGHT))
        .bg(rgb(theme.chrome))
        .text_color(rgb(theme.foreground))
        .text_size(px(13.0));
    match controls_side() {
        Side::Left => bar.child(controls).child(title),
        Side::Right => bar.child(title).child(controls),
    }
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

    #[test]
    fn windows_controls_right_flat() {
        assert_eq!(
            controls_layout(Os::Windows),
            (Side::Right, Order::MinMaxClose, Style::Flat)
        );
    }

    #[test]
    fn linux_controls_right_flat() {
        assert_eq!(
            controls_layout(Os::Linux),
            (Side::Right, Order::MinMaxClose, Style::Flat)
        );
    }

    #[test]
    fn windows_hides_system_title_bar() {
        assert!(hides_system_title_bar(Os::Windows));
        assert!(!hides_system_title_bar(Os::Linux));
        assert!(!hides_system_title_bar(Os::MacOs));
    }

    #[test]
    fn windows_chrome_uses_hit_test() {
        assert_eq!(chrome_input(Os::Windows), ChromeInput::HitTest);
        assert_eq!(chrome_input(Os::Linux), ChromeInput::Pointer);
        assert_eq!(chrome_input(Os::MacOs), ChromeInput::Pointer);
    }

    #[test]
    fn macos_controls_left_traffic_lights() {
        assert_eq!(
            controls_layout(Os::MacOs),
            (Side::Left, Order::CloseMinZoom, Style::TrafficLights)
        );
    }

    fn span_of(spans: &[(Slot, f32, f32)], slot: Slot) -> (f32, f32) {
        spans
            .iter()
            .find(|(s, ..)| *s == slot)
            .map_or_default(|&(_, start, end)| (start, end))
    }

    #[test]
    fn inset_skips_controls() {
        let (width, controls, inset) = (900.0, 120.0, 15.0);
        // Right corner: the close button ends at the window edge, the content keeps the inset.
        let right = slot_spans(&bar_slots(Some(Side::Right)), width, controls, inset);
        assert_eq!(span_of(&right, Slot::Controls), (width - controls, width));
        assert_eq!(
            span_of(&right, Slot::Content),
            (inset, width - controls - inset)
        );
        // Left corner: the controls start at the edge, the tabs start after them and the inset.
        let left = slot_spans(&bar_slots(Some(Side::Left)), width, controls, inset);
        assert_eq!(span_of(&left, Slot::Controls), (0.0, controls));
        assert_eq!(
            span_of(&left, Slot::Content),
            (controls + inset, width - inset)
        );
        // Without drawn controls only the two insets remain.
        let none = slot_spans(&bar_slots(None), width, controls, inset);
        assert_eq!(span_of(&none, Slot::Content), (inset, width - inset));
    }

    #[test]
    fn traffic_lights_follow_macos_order_and_colors() {
        let lights = lights(Order::CloseMinZoom);
        assert_eq!(
            lights.map(|l| (l.button, l.color)),
            [
                (Button::Close, 0xff_5f_57),
                (Button::Minimize, 0xfe_bc_2e),
                (Button::Zoom, 0x28_c8_40)
            ]
        );
        assert_eq!((LIGHT_SIZE, LIGHT_GAP), (12.0, 8.0));
        assert_eq!(super::lights(Order::MinMaxClose)[2].button, Button::Close);
    }
}
