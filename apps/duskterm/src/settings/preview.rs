//! Tabby's terminal preview on the Appearance and Color scheme pages: sample output drawn by
//! the real terminal renderer, so font, size, weights, ligatures, cursor and colors show as they
//! change.

use dt_config::{Config, CursorStyle};
use dt_core::theme::Theme;
use dt_render::{Geometry, GridShaper, SharedTerminal, TerminalElement, TextStyle};
use dt_term::{Terminal, TerminalConfig};
use gpui::{IntoElement, ParentElement, Styled, div, px};
use std::cell::{Cell, RefCell};
use std::rc::Rc;
use std::sync::{Arc, Mutex};

/// Rows of the preview, enough for the sample.
const ROWS: u16 = 11;

/// A shell session: prompt, a colored listing, text styles, ligatures and the 16 colors.
const SAMPLE: &str = concat!(
    "\x1b[32mdusk@raccoon\x1b[0m:\x1b[34m~/projects\x1b[0m$ ls -l\r\n",
    "drwxr-xr-x  4 dusk dusk 4096 \x1b[34;1mdocs\x1b[0m\r\n",
    "-rwxr-xr-x  1 dusk dusk 8192 \x1b[32;1mbuild.sh\x1b[0m\r\n",
    "-rw-r--r--  1 dusk dusk  512 README.md\r\n",
    "lrwxrwxrwx  1 dusk dusk   11 \x1b[36;1mlatest\x1b[0m -> docs\r\n",
    "\x1b[32mdusk@raccoon\x1b[0m:\x1b[34m~/projects\x1b[0m$ cat notes.txt\r\n",
    "\x1b[1mbold\x1b[0m \x1b[3mitalic\x1b[0m \x1b[4munderline\x1b[0m \x1b[2mdim\x1b[0m  => != === -> <= |>\r\n",
    "\x1b[30m\u{2588}\u{2588}\x1b[31m\u{2588}\u{2588}\x1b[32m\u{2588}\u{2588}\x1b[33m\u{2588}\u{2588}",
    "\x1b[34m\u{2588}\u{2588}\x1b[35m\u{2588}\u{2588}\x1b[36m\u{2588}\u{2588}\x1b[37m\u{2588}\u{2588}",
    "\x1b[90m\u{2588}\u{2588}\x1b[91m\u{2588}\u{2588}\x1b[92m\u{2588}\u{2588}\x1b[93m\u{2588}\u{2588}",
    "\x1b[94m\u{2588}\u{2588}\x1b[95m\u{2588}\u{2588}\x1b[96m\u{2588}\u{2588}\x1b[97m\u{2588}\u{2588}\x1b[0m\r\n",
    "\x1b[31mrm: cannot remove '/': Permission denied\x1b[0m\r\n",
    "\x1b[32mdusk@raccoon\x1b[0m:\x1b[34m~/projects\x1b[0m$ ",
);

fn sample(cols: u16) -> Terminal {
    let mut terminal = Terminal::new(TerminalConfig {
        cols,
        rows: ROWS,
        scrollback: 0,
    });
    terminal.feed(SAMPLE.as_bytes());
    terminal
}

/// The preview's terminal and the renderer state it keeps between frames.
pub(in crate::settings) struct Preview {
    terminal: SharedTerminal,
    geometry: Rc<Cell<Option<Geometry>>>,
    shaper: Rc<RefCell<GridShaper>>,
    on_grid: Rc<dyn Fn(u16, u16)>,
}

impl Preview {
    pub(in crate::settings) fn new() -> Self {
        let terminal: SharedTerminal = Arc::new(Mutex::new(sample(80)));
        let on_grid: Rc<dyn Fn(u16, u16)> = {
            let terminal = terminal.clone();
            // A new width rewrites the sample, so lines never wrap at the old width.
            Rc::new(move |cols, _| {
                if let Ok(mut term) = terminal.lock()
                    && term.size().0 != cols
                {
                    *term = sample(cols);
                }
            })
        };
        Self {
            terminal,
            geometry: Rc::new(Cell::new(None)),
            shaper: Rc::new(RefCell::new(GridShaper::new())),
            on_grid,
        }
    }

    /// The preview box with the current settings.
    pub(in crate::settings) fn element(&self, config: &Config, theme: Theme) -> impl IntoElement {
        let settings = &config.terminal;
        if let Ok(mut term) = self.terminal.lock() {
            let shape = match settings.cursor {
                CursorStyle::Block => dt_term::CursorShape::Block,
                CursorStyle::Beam => dt_term::CursorShape::Bar,
                CursorStyle::Underline => dt_term::CursorShape::Underline,
            };
            term.set_default_cursor(shape, false);
        }
        self.shaper.borrow_mut().set_ligatures(settings.ligatures);
        let text = TextStyle {
            font_size: settings.font_size,
            line_padding: settings.line_padding,
            padding: settings.padding,
            minimum_contrast: settings.minimum_contrast_ratio,
            weight: settings.font_weight,
            bold_weight: settings.font_weight_bold,
        };
        // A little taller than the rows need: the renderer measures the real cell height and
        // leaves the rest blank, as the terminal keeps its own row count.
        let height = (settings.font_size * 1.3 + 2.0 * settings.line_padding) * f32::from(ROWS)
            + 2.0 * settings.padding;
        let element = TerminalElement::new(
            self.terminal.clone(),
            theme,
            None,
            true,
            true,
            text,
            self.geometry.clone(),
            self.on_grid.clone(),
            Rc::new(|| {}),
            self.shaper.clone(),
        );
        div()
            .mb_4()
            .p(px(12.0))
            .rounded(px(4.0))
            .bg(gpui::rgb(theme.terminal_background))
            .child(div().h(px(height)).child(element))
    }
}
