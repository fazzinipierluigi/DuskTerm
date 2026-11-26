//! The custom color picker: a saturation and value square, a hue strip, a hex field, a preview
//! swatch, Apply and Cancel. Drawn with a few quads and two-stop gradients.
//!
//! Keys while the square has focus: arrows move in the square, Shift+arrows move the hue, Enter
//! applies, Escape cancels, Tab goes to the hex field, and typing a hex digit or `#` starts a new
//! value in the hex field.

use crate::text_field::{TextField, TextFieldEvent};
use dt_core::i18n::tr;
use dt_core::theme::Theme;
use gpui::{
    Bounds, Context, Entity, EventEmitter, FocusHandle, Hsla, KeyDownEvent, MouseButton,
    MouseDownEvent, MouseMoveEvent, Pixels, Point, Render, SharedString, Subscription, Window,
    canvas, div, hsla, linear_color_stop, linear_gradient, prelude::*, px, rgb,
};
use std::cell::Cell;
use std::rc::Rc;

/// The panel's inner width, and the square's height.
const WIDTH: f32 = 236.0;
const SQUARE_HEIGHT: f32 = 150.0;
const STRIP_HEIGHT: f32 = 14.0;
/// One arrow press in the square, and one Shift+arrow press on the hue, in degrees.
const STEP: f32 = 0.02;
const HUE_STEP: f32 = 5.0;

/// `#RRGGBB` (or without the `#`) to a color, any case.
pub(crate) fn parse_hex(text: &str) -> Option<u32> {
    let digits = text.trim();
    let digits = digits.strip_prefix('#').unwrap_or(digits);
    if digits.len() != 6 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    u32::from_str_radix(digits, 16).ok()
}

/// A color as the `#rrggbb` string tab colors are stored as.
pub(crate) fn format_hex(rgb: u32) -> String {
    format!("#{:06x}", rgb & 0x00ff_ffff)
}

#[allow(
    clippy::cast_possible_truncation,
    clippy::cast_sign_loss,
    reason = "the value is clamped to 0..=255 first"
)]
fn channel(value: f32) -> u32 {
    (value.clamp(0.0, 1.0) * 255.0).round() as u32
}

/// Hue in degrees, saturation and value in `0..=1`, to `0xRRGGBB`.
#[allow(
    clippy::many_single_char_names,
    reason = "the usual names of the color formula"
)]
pub(crate) fn hsv_to_rgb(h: f32, s: f32, v: f32) -> u32 {
    let (s, v) = (s.clamp(0.0, 1.0), v.clamp(0.0, 1.0));
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h {
        h if h < 1.0 => (c, x, 0.0),
        h if h < 2.0 => (x, c, 0.0),
        h if h < 3.0 => (0.0, c, x),
        h if h < 4.0 => (0.0, x, c),
        h if h < 5.0 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    (channel(r + m) << 16) | (channel(g + m) << 8) | channel(b + m)
}

/// `0xRRGGBB` to hue in degrees, saturation and value in `0..=1`.
#[allow(
    clippy::many_single_char_names,
    reason = "the usual names of the color formula"
)]
pub(crate) fn rgb_to_hsv(rgb: u32) -> (f32, f32, f32) {
    let part = |shift: u32| f32::from(u8::try_from((rgb >> shift) & 0xff).unwrap_or(0)) / 255.0;
    let (r, g, b) = (part(16), part(8), part(0));
    let max = r.max(g).max(b);
    let delta = max - r.min(g).min(b);
    let h = if delta <= 0.0 {
        0.0
    } else if (max - r).abs() < f32::EPSILON {
        60.0 * ((g - b) / delta).rem_euclid(6.0)
    } else if (max - g).abs() < f32::EPSILON {
        60.0 * ((b - r) / delta + 2.0)
    } else {
        60.0 * ((r - g) / delta + 4.0)
    };
    let s = if max <= 0.0 { 0.0 } else { delta / max };
    (h, s, max)
}

pub(crate) enum ColorPickerEvent {
    Picked(u32),
    Cancelled,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Drag {
    Square,
    Strip,
}

pub(crate) struct ColorPicker {
    hue: f32,
    saturation: f32,
    value: f32,
    /// The color shown and applied: exact when typed, else from the three values above.
    rgb: u32,
    /// The hex field holds a valid color.
    valid: bool,
    hex: Entity<TextField>,
    focus: FocusHandle,
    theme: Theme,
    drag: Option<Drag>,
    square: Rc<Cell<Bounds<Pixels>>>,
    strip: Rc<Cell<Bounds<Pixels>>>,
    _subscription: Subscription,
}

impl EventEmitter<ColorPickerEvent> for ColorPicker {}

impl ColorPicker {
    pub(crate) fn new(
        initial: u32,
        theme: Theme,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let rgb = initial & 0x00ff_ffff;
        let (hue, saturation, value) = rgb_to_hsv(rgb);
        let hex = cx.new(|cx| TextField::new(&format_hex(rgb), "#000000", theme, cx));
        let subscription = cx.subscribe_in(&hex, window, Self::on_hex_event);
        Self {
            hue,
            saturation,
            value,
            rgb,
            valid: true,
            hex,
            focus: cx.focus_handle(),
            theme,
            drag: None,
            square: Rc::default(),
            strip: Rc::default(),
            _subscription: subscription,
        }
    }

    pub(crate) fn focus_handle(&self) -> FocusHandle {
        self.focus.clone()
    }

    /// The square or the hex field has the keyboard.
    pub(crate) fn has_focus(&self, window: &Window, cx: &gpui::App) -> bool {
        self.focus.is_focused(window) || self.hex.read(cx).focus_handle().is_focused(window)
    }

    fn apply(&self, cx: &mut Context<Self>) {
        if self.valid {
            cx.emit(ColorPickerEvent::Picked(self.rgb));
        }
    }

    /// Takes the three values as the color and shows it in the hex field.
    fn take_hsv(&mut self, cx: &mut Context<Self>) {
        self.rgb = hsv_to_rgb(self.hue, self.saturation, self.value);
        self.valid = true;
        let text = format_hex(self.rgb);
        self.hex.update(cx, |field, cx| field.set_text(&text, cx));
        cx.notify();
    }

    fn on_hex_event(
        &mut self,
        _: &Entity<TextField>,
        event: &TextFieldEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            TextFieldEvent::Changed => {
                let parsed = parse_hex(self.hex.read(cx).text());
                self.valid = parsed.is_some();
                if let Some(rgb) = parsed {
                    let (hue, saturation, value) = rgb_to_hsv(rgb);
                    // Grays and black have no hue: the strip keeps its place.
                    if saturation > 0.0 && value > 0.0 {
                        self.hue = hue;
                    }
                    (self.rgb, self.saturation, self.value) = (rgb, saturation, value);
                }
                cx.notify();
            }
            TextFieldEvent::Submit => self.apply(cx),
            TextFieldEvent::Cancel => cx.emit(ColorPickerEvent::Cancelled),
            TextFieldEvent::Next { .. } => {
                window.focus(&self.focus);
                cx.notify();
            }
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        // The picker keeps every key: a form around it must not act on them.
        cx.stop_propagation();
        if !self.focus.is_focused(window) {
            return;
        }
        let keystroke = &event.keystroke;
        let shift = keystroke.modifiers.shift;
        let (ds, dv, dh) = match (keystroke.key.as_str(), shift) {
            ("left", false) => (-STEP, 0.0, 0.0),
            ("right", false) => (STEP, 0.0, 0.0),
            ("up", false) => (0.0, STEP, 0.0),
            ("down", false) => (0.0, -STEP, 0.0),
            ("left" | "down", true) => (0.0, 0.0, -HUE_STEP),
            ("right" | "up", true) => (0.0, 0.0, HUE_STEP),
            ("enter", _) => return self.apply(cx),
            ("escape", _) => return cx.emit(ColorPickerEvent::Cancelled),
            ("tab", _) => {
                window.focus(&self.hex.read(cx).focus_handle());
                return cx.notify();
            }
            _ => {
                // A hex digit or `#` starts a new value in the hex field.
                if let Some(text) = keystroke.key_char.as_deref().filter(|text| {
                    !keystroke.modifiers.control
                        && !keystroke.modifiers.alt
                        && !keystroke.modifiers.platform
                        && text.chars().all(|c| c == '#' || c.is_ascii_hexdigit())
                        && !text.is_empty()
                }) {
                    let text = text.to_owned();
                    self.hex.update(cx, |field, cx| field.set_text(&text, cx));
                    self.valid = parse_hex(&text).is_some();
                    window.focus(&self.hex.read(cx).focus_handle());
                    cx.notify();
                }
                return;
            }
        };
        self.saturation = (self.saturation + ds).clamp(0.0, 1.0);
        self.value = (self.value + dv).clamp(0.0, 1.0);
        self.hue = (self.hue + dh).clamp(0.0, 359.9);
        self.take_hsv(cx);
    }

    /// Moves the dragged marker to a window position; the workspace forwards moves outside the
    /// panel here so a drag keeps going past its edge.
    pub(crate) fn drag_to(
        &mut self,
        position: Point<Pixels>,
        pressed: bool,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = self.drag else {
            return;
        };
        if !pressed {
            self.drag = None;
            return;
        }
        let fraction = |bounds: Bounds<Pixels>| {
            let x = f32::from(position.x - bounds.origin.x) / f32::from(bounds.size.width).max(1.0);
            let y =
                f32::from(position.y - bounds.origin.y) / f32::from(bounds.size.height).max(1.0);
            (x.clamp(0.0, 1.0), y.clamp(0.0, 1.0))
        };
        match drag {
            Drag::Square => {
                let (x, y) = fraction(self.square.get());
                self.saturation = x;
                self.value = 1.0 - y;
            }
            Drag::Strip => self.hue = (fraction(self.strip.get()).0 * 360.0).min(359.9),
        }
        self.take_hsv(cx);
    }

    pub(crate) fn end_drag(&mut self) {
        self.drag = None;
    }

    fn start_drag(
        &mut self,
        drag: Drag,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        cx.stop_propagation();
        window.focus(&self.focus);
        self.drag = Some(drag);
        self.drag_to(event.position, true, cx);
    }

    fn button(&self, id: &'static str, label: &str, primary: bool) -> gpui::Stateful<gpui::Div> {
        let theme = self.theme;
        let button = div()
            .id(id)
            .px_3()
            .py_1()
            .rounded(px(4.0))
            .cursor_pointer()
            .child(SharedString::from(tr(label).to_owned()));
        if primary {
            button
                .bg(Hsla::from(rgb(theme.primary)).opacity(if self.valid { 1.0 } else { 0.4 }))
                .text_color(rgb(theme.background))
        } else {
            button
                .border_1()
                .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.3))
                .text_color(rgb(theme.foreground))
        }
    }
}

/// A canvas that records where its parent was laid out, for the mouse.
fn bounds_probe(cell: &Rc<Cell<Bounds<Pixels>>>) -> impl IntoElement + use<> {
    let cell = cell.clone();
    canvas(move |bounds, _, _| cell.set(bounds), |_, (), _, _| ())
        .absolute()
        .size_full()
}

impl ColorPicker {
    fn render_square(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let pure = hsla(self.hue / 360.0, 1.0, 0.5, 1.0);
        let marker = |x: f32, y: f32, size: f32| {
            div()
                .absolute()
                .left(px(x - size / 2.0))
                .top(px(y - size / 2.0))
                .size(px(size))
                .rounded_full()
                .border_2()
                .border_color(gpui::white())
                .shadow_sm()
        };
        div()
            .id("color-square")
            .relative()
            .w(px(WIDTH))
            .h(px(SQUARE_HEIGHT))
            .rounded(px(3.0))
            .bg(pure)
            .cursor_crosshair()
            .child(bounds_probe(&self.square))
            .child(
                div()
                    .absolute()
                    .size_full()
                    .rounded(px(3.0))
                    .bg(linear_gradient(
                        90.0,
                        linear_color_stop(hsla(0.0, 0.0, 1.0, 1.0), 0.0),
                        linear_color_stop(hsla(0.0, 0.0, 1.0, 0.0), 1.0),
                    )),
            )
            .child(
                div()
                    .absolute()
                    .size_full()
                    .rounded(px(3.0))
                    .bg(linear_gradient(
                        180.0,
                        linear_color_stop(hsla(0.0, 0.0, 0.0, 0.0), 0.0),
                        linear_color_stop(hsla(0.0, 0.0, 0.0, 1.0), 1.0),
                    )),
            )
            .child(marker(
                self.saturation * WIDTH,
                (1.0 - self.value) * SQUARE_HEIGHT,
                12.0,
            ))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.start_drag(Drag::Square, event, window, cx);
                }),
            )
    }

    fn render_strip(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        // Six two-stop gradients make the hue strip.
        let mut strip = div()
            .id("color-hue")
            .relative()
            .flex()
            .w(px(WIDTH))
            .h(px(STRIP_HEIGHT))
            .rounded(px(3.0))
            .overflow_hidden()
            .cursor_pointer()
            .child(bounds_probe(&self.strip));
        for segment in 0..6u8 {
            let start = f32::from(segment) / 6.0;
            strip = strip.child(div().flex_1().h_full().bg(linear_gradient(
                90.0,
                linear_color_stop(hsla(start, 1.0, 0.5, 1.0), 0.0),
                linear_color_stop(hsla(start + 1.0 / 6.0, 1.0, 0.5, 1.0), 1.0),
            )));
        }
        strip
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left(px(self.hue / 360.0 * WIDTH - 2.0))
                    .w(px(4.0))
                    .h_full()
                    .border_1()
                    .border_color(gpui::black())
                    .bg(gpui::white()),
            )
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, event, window, cx| {
                    this.start_drag(Drag::Strip, event, window, cx);
                }),
            )
    }
}

impl Render for ColorPicker {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = self.theme;
        let square = self.render_square(cx);
        let strip = self.render_strip(cx);
        let focused = self.focus.is_focused(window);
        div()
            .id("color-picker")
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_move(cx.listener(|this, event: &MouseMoveEvent, _, cx| {
                this.drag_to(
                    event.position,
                    event.pressed_button == Some(MouseButton::Left),
                    cx,
                );
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _, _, _| this.end_drag()),
            )
            .w(px(WIDTH + 24.0))
            .p_3()
            .flex()
            .flex_col()
            .gap_3()
            .bg(rgb(theme.panel))
            .border_1()
            .border_color(Hsla::from(rgb(theme.primary)).opacity(if focused { 1.0 } else { 0.5 }))
            .rounded_md()
            .text_size(px(13.0))
            .child(square)
            .child(strip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .id("color-preview")
                            .flex_none()
                            .size(px(30.0))
                            .rounded(px(3.0))
                            .border_1()
                            .border_color(Hsla::from(rgb(theme.foreground)).opacity(0.3))
                            .bg(rgb(self.rgb)),
                    )
                    .child(div().flex_1().child(self.hex.clone())),
            )
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        self.button("color-cancel", "Cancel", false).on_click(
                            cx.listener(|_, _, _, cx| cx.emit(ColorPickerEvent::Cancelled)),
                        ),
                    )
                    .child(
                        self.button("color-apply", "Apply", true)
                            .on_click(cx.listener(|this, _, _, cx| this.apply(cx))),
                    ),
            )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn channels(rgb: u32) -> [i32; 3] {
        [
            i32::try_from(rgb >> 16).unwrap_or(0),
            i32::try_from((rgb >> 8) & 0xff).unwrap_or(0),
            i32::try_from(rgb & 0xff).unwrap_or(0),
        ]
    }

    #[test]
    fn hsv_round_trip() {
        for rgb in [
            0xff_00_00, 0x00_ff_00, 0x00_00_ff, 0xff_ff_ff, 0, 0x3a_7b_d5,
        ] {
            let (h, s, v) = rgb_to_hsv(rgb);
            let back = hsv_to_rgb(h, s, v);
            for (a, b) in channels(rgb).into_iter().zip(channels(back)) {
                assert!((a - b).abs() <= 1, "{rgb:06x} came back as {back:06x}");
            }
        }
    }

    #[test]
    fn hex_parsing() {
        assert_eq!(parse_hex("#3a7bd5"), Some(0x3a_7b_d5));
        assert_eq!(parse_hex("3A7BD5"), Some(0x3a_7b_d5));
        assert_eq!(parse_hex("#3a7bd"), None);
        assert_eq!(parse_hex("zzzzzz"), None);
        assert_eq!(parse_hex(""), None);
    }

    #[test]
    fn custom_entry_is_last() {
        let items = crate::tab_menu::color_items(None);
        let titles: Vec<&str> = items.iter().map(|item| item.title.as_str()).collect();
        assert_eq!(
            titles,
            [
                "No color",
                "Blue",
                "Green",
                "Orange",
                "Purple",
                "Red",
                "Yellow",
                "Custom…"
            ]
        );
        // A color outside the presets marks the custom entry.
        let items = crate::tab_menu::color_items(Some("#3a7bd5"));
        assert!(items.last().is_some_and(|item| item.detail.is_some()));
        assert_eq!(items.iter().filter(|item| item.detail.is_some()).count(), 1);
    }
}
