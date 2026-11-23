//! Stage 2 GPUI prototype: tabs, nested 2x2 split, settings form and command palette.

use futures::StreamExt;
use futures::channel::mpsc::unbounded;
use gpui::{
    AnyElement, App, Application, Bounds, ClickEvent, Context, FocusHandle, Hsla, KeyDownEvent, MouseButton, Render,
    Rgba, SharedString, TextRun, Window, WindowBounds, WindowOptions, canvas, div, fill, font, point, prelude::*, px,
    rgb, size,
};
use spike_common::{PtySession, auto_input_count, probe_frame_timed, probe_input};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::time::{Duration, Instant};

const CELL_W: f32 = 9.6;
const CELL_H: f32 = 19.0;
const FONT_SIZE: f32 = 16.0;
const BG: u32 = 0x1a1b26;
const PANEL: u32 = 0x24283b;
const FG: u32 = 0xc0caf5;
const ACCENT: u32 = 0xe0af68;
const COMMANDS: &[&str] = &["Show terminals", "Show settings", "Focus next pane", "Toggle ligatures", "Next theme"];
const THEMES: &[&str] = &["Dusk", "Midnight", "Amber"];

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Terminals,
    Settings,
}

enum Node {
    Leaf(usize),
    Split { horizontal: bool, first: Box<Node>, second: Box<Node> },
}

struct Pane {
    session: PtySession,
    /// Grid size in the high and low 16 bits.
    grid: Arc<AtomicU32>,
}

enum Wake {
    Output,
    AutoKey,
}

struct Prototype {
    panes: Vec<Pane>,
    tree: Node,
    focused: usize,
    page: Page,
    palette: Option<(String, usize)>,
    font_size: u32,
    ligatures: bool,
    theme: usize,
    focus: FocusHandle,
}

fn palette_color(color: u32, default: u32) -> Hsla {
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

fn pane_canvas(pane: &Pane) -> impl IntoElement {
    let term = pane.session.term.clone();
    let gate: Arc<AtomicBool> = pane.session.frame_gate();
    let grid = pane.grid.clone();
    canvas(
        |_, _, _| (),
        move |bounds, (), window, cx| {
            gate.store(false, Ordering::Release);
            let cols = (f32::from(bounds.size.width) / CELL_W).floor().clamp(2.0, 500.0) as u16;
            let rows = (f32::from(bounds.size.height) / CELL_H).floor().clamp(1.0, 200.0) as u16;
            grid.store((u32::from(cols) << 16) | u32::from(rows), Ordering::Release);
            let base = font("monospace");
            let Ok(term) = term.lock() else { return };
            let (term_cols, term_rows) = term.size();
            for y in 0..rows.min(term_rows) {
                let row = term.visible_row(y);
                let row = &row[..row.len().min(usize::from(cols.min(term_cols)))];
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
                        window.paint_quad(fill(Bounds::new(at, area), palette_color(style.bg, BG)));
                    }
                    runs.push(TextRun {
                        len: text.len() - before,
                        font: base.clone(),
                        color: palette_color(style.fg, FG),
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    });
                }
                if text.trim().is_empty() {
                    continue;
                }
                let shaped =
                    window.text_system().shape_line(SharedString::from(text), px(FONT_SIZE), &runs, Some(px(CELL_W)));
                let _ = shaped.paint(origin, px(CELL_H), window, cx);
            }
        },
    )
    .size_full()
}

impl Prototype {
    fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (tx, mut rx) = unbounded();
        let first = std::env::var("DT_PANE0_CMD").ok().or_else(|| std::env::var("DT_SPIKE_CMD").ok());
        let idle = std::env::var("DT_SPIKE_CMD").ok();
        let mut panes = Vec::with_capacity(4);
        for index in 0..4 {
            let notify = tx.clone();
            let script = if index == 0 { first.clone() } else { idle.clone() };
            let session = PtySession::spawn_script(66, 20, script, index == 1, move || {
                let _ = notify.unbounded_send(Wake::Output);
            })
            .expect("PTY spawn failed");
            panes.push(Pane { session, grid: Arc::new(AtomicU32::new((66 << 16) | 20)) });
        }
        let count = auto_input_count();
        if count > 0 {
            let keys = tx.clone();
            std::thread::spawn(move || {
                std::thread::sleep(Duration::from_secs(1));
                for _ in 0..count {
                    if keys.unbounded_send(Wake::AutoKey).is_err() {
                        return;
                    }
                    std::thread::sleep(Duration::from_millis(33));
                }
            });
        }
        cx.spawn(async move |this, cx| {
            while let Some(wake) = rx.next().await {
                let updated = this.update(cx, |view, cx| match wake {
                    Wake::Output => cx.notify(),
                    Wake::AutoKey => {
                        probe_input();
                        view.panes[1].session.write(b"x");
                    }
                });
                if updated.is_err() {
                    break;
                }
            }
        })
        .detach();
        let leaf = |index| Box::new(Node::Leaf(index));
        let tree = Node::Split {
            horizontal: false,
            first: Box::new(Node::Split { horizontal: true, first: leaf(0), second: leaf(1) }),
            second: Box::new(Node::Split { horizontal: true, first: leaf(2), second: leaf(3) }),
        };
        let focus = cx.focus_handle();
        window.focus(&focus);
        Self {
            panes,
            tree,
            focused: 1,
            page: Page::Terminals,
            palette: None,
            font_size: 12,
            ligatures: true,
            theme: 0,
            focus,
        }
    }

    fn matches(query: &str) -> Vec<&'static str> {
        let query = query.to_lowercase();
        COMMANDS.iter().copied().filter(|command| command.to_lowercase().contains(&query)).collect()
    }

    fn run_command(&mut self, command: &str) {
        match command {
            "Show terminals" => self.page = Page::Terminals,
            "Show settings" => self.page = Page::Settings,
            "Focus next pane" => self.focused = (self.focused + 1) % self.panes.len(),
            "Toggle ligatures" => self.ligatures = !self.ligatures,
            "Next theme" => self.theme = (self.theme + 1) % THEMES.len(),
            _ => {}
        }
    }

    fn on_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let keystroke = &event.keystroke;
        if keystroke.modifiers.control && keystroke.modifiers.shift && keystroke.key == "p" {
            self.palette = if self.palette.is_some() { None } else { Some((String::new(), 0)) };
            cx.notify();
            return;
        }
        if let Some((query, selected)) = &mut self.palette {
            match keystroke.key.as_str() {
                "escape" => self.palette = None,
                "backspace" => {
                    query.pop();
                    *selected = 0;
                }
                "down" => *selected += 1,
                "up" => *selected = selected.saturating_sub(1),
                "enter" => {
                    let found = Self::matches(query);
                    if let Some(command) = found.get((*selected).min(found.len().saturating_sub(1))).copied() {
                        self.palette = None;
                        self.run_command(command);
                    }
                }
                _ => {
                    if let Some(text) = &keystroke.key_char {
                        query.push_str(text);
                        *selected = 0;
                    }
                }
            }
            cx.notify();
            return;
        }
        if self.page != Page::Terminals {
            return;
        }
        let session = &mut self.panes[self.focused].session;
        if let Some(text) = &keystroke.key_char {
            probe_input();
            session.write(text.as_bytes());
        } else if keystroke.key == "enter" {
            probe_input();
            session.write(b"\r");
        }
    }

    fn render_node(&self, node: &Node, cx: &mut Context<Self>) -> AnyElement {
        match node {
            Node::Leaf(index) => {
                let index = *index;
                let border = if index == self.focused { ACCENT } else { PANEL };
                div()
                    .id(("pane", index))
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .overflow_hidden()
                    .border_1()
                    .border_color(rgb(border))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            this.focused = index;
                            cx.notify();
                        }),
                    )
                    .child(pane_canvas(&self.panes[index]))
                    .into_any_element()
            }
            Node::Split { horizontal, first, second } => {
                let first = self.render_node(first, cx);
                let second = self.render_node(second, cx);
                div()
                    .flex()
                    .flex_1()
                    .min_w_0()
                    .min_h_0()
                    .when(*horizontal, |d| d.flex_row())
                    .when(!*horizontal, |d| d.flex_col())
                    .child(first)
                    .child(second)
                    .into_any_element()
            }
        }
    }

    fn tab(&self, id: usize, label: &'static str, page: Page, cx: &mut Context<Self>) -> impl IntoElement {
        div()
            .id(("tab", id))
            .px_3()
            .py_1()
            .cursor_pointer()
            .when(self.page == page, |d| d.bg(rgb(BG)).text_color(rgb(ACCENT)))
            .child(label)
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                this.page = page;
                cx.notify();
            }))
    }

    fn settings(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let button = |id: usize, label: &'static str| {
            div().id(("setting", id)).px_2().bg(rgb(PANEL)).cursor_pointer().child(label)
        };
        div()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .flex_1()
            .child(div().text_color(rgb(ACCENT)).child("Settings"))
            .child(
                div()
                    .flex()
                    .gap_2()
                    .child("Font size")
                    .child(button(0, "-").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.font_size = this.font_size.saturating_sub(1).max(6);
                        cx.notify();
                    })))
                    .child(format!("{} pt", self.font_size))
                    .child(button(1, "+").on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                        this.font_size = (this.font_size + 1).min(48);
                        cx.notify();
                    }))),
            )
            .child(div().flex().gap_2().child("Ligatures").child(
                button(2, if self.ligatures { "On" } else { "Off" }).on_click(cx.listener(
                    |this, _: &ClickEvent, _, cx| {
                        this.ligatures = !this.ligatures;
                        cx.notify();
                    },
                )),
            ))
            .child("Theme")
            .children(THEMES.iter().enumerate().map(|(index, theme)| {
                let selected = index == self.theme;
                div()
                    .id(("theme", index))
                    .px_2()
                    .cursor_pointer()
                    .when(selected, |d| d.bg(rgb(PANEL)).text_color(rgb(ACCENT)))
                    .child(*theme)
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.theme = index;
                        cx.notify();
                    }))
            }))
    }

    fn palette_overlay(&self) -> Option<impl IntoElement> {
        let (query, selected) = self.palette.as_ref()?;
        let found = Self::matches(query);
        let selected = (*selected).min(found.len().saturating_sub(1));
        Some(
            div()
                .absolute()
                .top_10()
                .left_1_4()
                .w_1_2()
                .bg(rgb(PANEL))
                .border_1()
                .border_color(rgb(ACCENT))
                .p_2()
                .child(format!("> {query}"))
                .children(found.into_iter().enumerate().map(move |(index, command)| {
                    div().px_2().when(index == selected, |d| d.bg(rgb(BG)).text_color(rgb(ACCENT))).child(command)
                })),
        )
    }
}

impl Render for Prototype {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let start = Instant::now();
        for pane in &self.panes {
            let packed = pane.grid.load(Ordering::Acquire);
            let (cols, rows) = ((packed >> 16) as u16, packed as u16);
            let current = pane.session.term.lock().map(|term| term.size()).unwrap_or((cols, rows));
            if current != (cols, rows) {
                pane.session.resize(cols, rows);
            }
        }
        let body = if self.page == Page::Terminals {
            self.render_node(&self.tree, cx)
        } else {
            self.settings(cx).into_any_element()
        };
        let has_output = self.panes[1].session.has_output.clone();
        let tabs = div()
            .flex()
            .bg(rgb(PANEL))
            .child(self.tab(0, "Terminals", Page::Terminals, cx))
            .child(self.tab(1, "Settings", Page::Settings, cx));
        div()
            .relative()
            .flex()
            .flex_col()
            .size_full()
            .bg(rgb(BG))
            .text_color(rgb(FG))
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key))
            .child(tabs)
            .child(div().flex().flex_1().min_h_0().child(body))
            .children(self.palette_overlay())
            .child(
                canvas(
                    |_, _, _| (),
                    move |_, (), _, _| probe_frame_timed(has_output.load(Ordering::Relaxed), start),
                )
                .absolute()
                .size_0(),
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
        cx.open_window(options, |window, cx| cx.new(|cx| Prototype::new(window, cx))).expect("window failed");
        cx.activate(true);
    });
}
