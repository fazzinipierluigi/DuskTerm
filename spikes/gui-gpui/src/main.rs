//! Stage 1 GPUI spike: one window, PTY, shared grid, event-driven redraw.

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{
    App, Application, Bounds, Context, FocusHandle, Hsla, KeyDownEvent, Render, Rgba, SharedString, TextRun, Window,
    WindowBounds, WindowOptions, canvas, div, fill, font, point, prelude::*, px, rgb, size,
};
use spike_common::{PtySession, auto_input_count, probe_frame_timed, probe_input};
use std::sync::atomic::Ordering;
use std::time::{Duration, Instant};

const CELL_W: f32 = 9.6;
const CELL_H: f32 = 19.0;
const FONT_SIZE: f32 = 16.0;
const COLS: u16 = 133;
const ROWS: u16 = 42;

enum Wake {
    Output,
    AutoKey,
}

struct TermView {
    session: PtySession,
    focus: FocusHandle,
}

fn palette(color: u32, default: u32) -> Hsla {
    const ANSI: [u32; 16] = [
        0x1a1b26, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
        0x414868, 0xff9e64, 0xb9f27c, 0xffd580, 0x9db9ff, 0xd0b5ff, 0xa4e1ff, 0xffffff,
    ];
    let value = match color {
        u32::MAX => default,
        c if c & 0xff00_0000 == 0x0100_0000 => ANSI[(c & 0xf) as usize],
        c => c,
    };
    let color: Rgba = rgb(value);
    color.into()
}

fn spawn_auto_input(tx: UnboundedSender<Wake>) {
    let count = auto_input_count();
    if count == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        for _ in 0..count {
            if tx.unbounded_send(Wake::AutoKey).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(33));
        }
    });
}

impl TermView {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = unbounded();
        spawn_auto_input(tx.clone());
        let session = PtySession::spawn(COLS, ROWS, move || {
            let _ = tx.unbounded_send(Wake::Output);
        })
        .expect("PTY spawn failed");
        cx.spawn(async move |this, cx| {
            while let Some(wake) = rx.next().await {
                let updated = this.update(cx, |view, cx| match wake {
                    Wake::Output => cx.notify(),
                    Wake::AutoKey => {
                        probe_input();
                        view.session.write(b"x");
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self { session, focus }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, _: &mut Context<Self>) {
        if let Some(text) = &event.keystroke.key_char {
            probe_input();
            self.session.write(text.as_bytes());
        } else if event.keystroke.key == "enter" {
            probe_input();
            self.session.write(b"\r");
        }
    }
}

impl Render for TermView {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let term = self.session.term.clone();
        let has_output = self.session.has_output.clone();
        let gate = self.session.frame_gate();
        div()
            .size_full()
            .bg(rgb(0x1a1b26))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, (), window, cx| {
                        let paint_start = Instant::now();
                        // Clear before reading, so output arriving during paint wakes the next frame.
                        gate.store(false, Ordering::Release);
                        let base = font("monospace");
                        if let Ok(term) = term.lock() {
                            for y in 0..ROWS {
                                let row = term.visible_row(y);
                                let mut text = String::new();
                                let mut runs: Vec<TextRun> = Vec::new();
                                let origin = bounds.origin + point(px(0.0), px(f32::from(y) * CELL_H));
                                let mut x = 0;
                                while x < row.len() {
                                    let style = row[x].style;
                                    let (start, before) = (x, text.len());
                                    while x < row.len() && row[x].style == style {
                                        text.push_str(&row[x].text());
                                        x += 1;
                                    }
                                    if style.bg != u32::MAX {
                                        let at = origin + point(px(start as f32 * CELL_W), px(0.0));
                                        let area = size(px((x - start) as f32 * CELL_W), px(CELL_H));
                                        window.paint_quad(fill(Bounds::new(at, area), palette(style.bg, 0x1a1b26)));
                                    }
                                    runs.push(TextRun {
                                        len: text.len() - before,
                                        font: base.clone(),
                                        color: palette(style.fg, 0xc0caf5),
                                        background_color: None,
                                        underline: None,
                                        strikethrough: None,
                                    });
                                }
                                if text.trim().is_empty() {
                                    continue;
                                }
                                let shaped = window.text_system().shape_line(
                                    SharedString::from(text),
                                    px(FONT_SIZE),
                                    &runs,
                                    Some(px(CELL_W)),
                                );
                                let _ = shaped.paint(origin, px(CELL_H), window, cx);
                            }
                        }
                        probe_frame_timed(has_output.load(Ordering::Relaxed), paint_start);
                    },
                )
                .size_full(),
            )
    }
}

fn main() {
    Application::new().run(|cx: &mut App| {
        let bounds = Bounds::centered(None, size(px(1280.0), px(800.0)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            ..WindowOptions::default()
        };
        cx.open_window(options, |window, cx| cx.new(|cx| TermView::new(window, cx)))
            .expect("window failed");
        cx.activate(true);
    });
}
