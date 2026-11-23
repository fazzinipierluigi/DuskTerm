//! Stage 1 iced spike: one window, PTY, shared grid, event-driven redraw.

use futures::StreamExt;
use futures::channel::mpsc::{UnboundedReceiver, UnboundedSender, unbounded};
use iced::widget::canvas::{self, Cache, Canvas, Geometry, Text};
use iced::{Color, Element, Fill, Font, Pixels, Point, Rectangle, Renderer, Size, Subscription, Theme, keyboard, mouse};
use spike_common::{PtySession, auto_input_count, probe_frame, probe_input};
use std::sync::Mutex;
use std::sync::atomic::Ordering;
use std::time::Duration;

const CELL_W: f32 = 9.6;
const CELL_H: f32 = 19.0;
const FONT_SIZE: f32 = 16.0;
const COLS: u16 = 133;
const ROWS: u16 = 42;

static WAKE_RX: Mutex<Option<UnboundedReceiver<Message>>> = Mutex::new(None);

#[derive(Clone, Debug)]
enum Message {
    Output,
    AutoKey,
    Keyboard(keyboard::Event),
}

struct App {
    session: PtySession,
    cache: Cache,
}

fn palette(color: u32, default: Color) -> Color {
    const ANSI: [u32; 16] = [
        0x1a1b26, 0xf7768e, 0x9ece6a, 0xe0af68, 0x7aa2f7, 0xbb9af7, 0x7dcfff, 0xc0caf5,
        0x414868, 0xff9e64, 0xb9f27c, 0xffd580, 0x9db9ff, 0xd0b5ff, 0xa4e1ff, 0xffffff,
    ];
    let value = match color {
        u32::MAX => return default,
        c if c & 0xff00_0000 == 0x0100_0000 => ANSI[(c & 0xf) as usize],
        c => c,
    };
    Color::from_rgb8((value >> 16) as u8, (value >> 8) as u8, value as u8)
}

fn spawn_auto_input(tx: UnboundedSender<Message>) {
    let count = auto_input_count();
    if count == 0 {
        return;
    }
    std::thread::spawn(move || {
        std::thread::sleep(Duration::from_secs(1));
        for _ in 0..count {
            if tx.unbounded_send(Message::AutoKey).is_err() {
                return;
            }
            std::thread::sleep(Duration::from_millis(33));
        }
    });
}

impl App {
    fn new() -> Self {
        let (tx, rx) = unbounded();
        *WAKE_RX.lock().expect("wake lock") = Some(rx);
        spawn_auto_input(tx.clone());
        let session = PtySession::spawn(COLS, ROWS, move || {
            let _ = tx.unbounded_send(Message::Output);
        })
        .expect("PTY spawn failed");
        Self { session, cache: Cache::new() }
    }

    fn update(&mut self, message: Message) {
        match message {
            Message::Output => {
                self.session.acknowledge();
                self.cache.clear();
            }
            Message::AutoKey => {
                probe_input();
                self.session.write(b"x");
            }
            Message::Keyboard(keyboard::Event::KeyPressed { text: Some(text), .. }) => {
                probe_input();
                self.session.write(text.as_bytes());
            }
            Message::Keyboard(_) => {}
        }
    }

    fn view(&self) -> Element<'_, Message> {
        Canvas::new(self).width(Fill).height(Fill).into()
    }

    fn subscription(&self) -> Subscription<Message> {
        let wake = Subscription::run(|| {
            WAKE_RX.lock().expect("wake lock").take().expect("single subscription").map(|m| m)
        });
        Subscription::batch([wake, keyboard::listen().map(Message::Keyboard)])
    }
}

impl canvas::Program<Message> for App {
    type State = ();

    fn draw(&self, _: &(), renderer: &Renderer, _: &Theme, bounds: Rectangle, _: mouse::Cursor) -> Vec<Geometry> {
        let background = Color::from_rgb8(0x1a, 0x1b, 0x26);
        let foreground = Color::from_rgb8(0xc0, 0xca, 0xf5);
        vec![self.cache.draw(renderer, bounds.size(), |frame| {
            frame.fill_rectangle(Point::ORIGIN, bounds.size(), background);
            if let Ok(term) = self.session.term.lock() {
                for y in 0..ROWS {
                    let row = term.visible_row(y);
                    let mut x = 0;
                    while x < row.len() {
                        let style = row[x].style;
                        let start = x;
                        let mut content = String::new();
                        while x < row.len() && row[x].style == style {
                            content.push_str(&row[x].text());
                            x += 1;
                        }
                        let position = Point::new(f32::from(start as u16) * CELL_W, f32::from(y) * CELL_H);
                        if style.bg != u32::MAX {
                            let size = Size::new((x - start) as f32 * CELL_W, CELL_H);
                            frame.fill_rectangle(position, size, palette(style.bg, background));
                        }
                        if !content.trim().is_empty() {
                            frame.fill_text(Text {
                                content,
                                position,
                                color: palette(style.fg, foreground),
                                size: Pixels(FONT_SIZE),
                                font: Font::MONOSPACE,
                                ..Text::default()
                            });
                        }
                    }
                }
            }
            probe_frame(self.session.has_output.load(Ordering::Relaxed));
        })]
    }
}

fn main() -> iced::Result {
    iced::application(App::new, App::update, App::view)
        .title("DuskTerm spike (iced)")
        .subscription(App::subscription)
        .window_size((1280.0, 800.0))
        .run()
}
