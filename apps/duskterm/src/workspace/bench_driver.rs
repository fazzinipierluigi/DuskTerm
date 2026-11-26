//! Bench driver for the Windows benchmark kit, compiled only with `bench-telemetry`.
//!
//! `run.ps1` appends one command per line to `$DT_BENCH_DRIVER`; the workspace polls the file
//! every 100 ms and runs each new complete line, then writes an `ack` with its line number to
//! the telemetry file. Commands:
//!
//! - `action <id>`: a workspace action, as a hotkey would run it (`new-tab`, `split-right`...).
//! - `send <text>`: types into the focused pane; `\r`, `\n`, `\e` and `\\` are escapes.
//! - `module <id> on|off`: turns a built-in module on or off, as the settings page does.
//! - `modules`: writes the module ids and their state.
//! - `resize <width> <height>`: resizes the window, in logical pixels.
//! - `gpu`: writes the GPU adapter again.
//! - `mark <name>`: writes a `mark` line, so `run.ps1` can split paint times by phase.
//! - `quit`: quits the app.

use super::Workspace;
use gpui::{Context, Window, px, size};
use std::time::Duration;

const POLL: Duration = Duration::from_millis(100);

/// Decodes the escapes of a `send` command.
pub(super) fn unescape(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c != '\\' {
            out.push(c);
            continue;
        }
        match chars.next() {
            Some('r') => out.push('\r'),
            Some('n') => out.push('\n'),
            Some('e') => out.push('\u{1b}'),
            Some('t') => out.push('\t'),
            // `\\` and a trailing backslash give one backslash.
            Some('\\') | None => out.push('\\'),
            // Any other backslash stays as typed, so a Windows path survives unescaped.
            Some(other) => {
                out.push('\\');
                out.push(other);
            }
        }
    }
    out
}

/// The complete lines of `text` after the first `done` ones.
pub(super) fn new_lines(text: &str, done: usize) -> Vec<String> {
    let complete = text.rfind('\n').map_or("", |end| &text[..end]);
    complete
        .lines()
        .skip(done)
        .map(|line| line.trim_end_matches('\r').to_owned())
        .collect()
}

impl Workspace {
    /// Writes the GPU adapter and follows the driver file, when telemetry is on.
    pub(super) fn start_bench_driver(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        crate::telemetry::gpu(window.gpu_specs());
        self.write_bench_modules();
        let Some(path) = crate::telemetry::driver_file() else {
            return;
        };
        cx.spawn_in(window, async move |this, cx| {
            let mut done = 0_usize;
            loop {
                cx.background_executor().timer(POLL).await;
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                for line in new_lines(&text, done) {
                    done += 1;
                    let sequence = u64::try_from(done).unwrap_or(u64::MAX);
                    let result = this.update_in(cx, |workspace, window, cx| {
                        let ok = workspace.bench_command(&line, window, cx);
                        crate::telemetry::ack(sequence, ok);
                    });
                    if result.is_err() {
                        return;
                    }
                }
            }
        })
        .detach();
    }

    fn write_bench_modules(&self) {
        let rows: Vec<(String, bool)> = self
            .builtin_module_rows()
            .into_iter()
            .map(|row| (row.id, row.enabled))
            .collect();
        crate::telemetry::modules(&rows);
    }

    /// Runs one driver command. Returns false when it is unknown or malformed.
    fn bench_command(&mut self, line: &str, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let (verb, rest) = line.split_once(' ').unwrap_or((line, ""));
        match verb {
            // An id that is not a built-in action is refused, so `run.ps1` sees `ok: false`.
            "action" if dt_core::commands::action(rest).is_some() => {
                self.run_action(rest, window, cx);
            }
            "send" => self.send_text(unescape(rest), cx),
            "module" => {
                let Some((id, state)) = rest.split_once(' ') else {
                    return false;
                };
                let want = match state {
                    "on" => true,
                    "off" => false,
                    _ => return false,
                };
                if self.module_enabled(id) != want {
                    self.toggle_module(id, cx);
                }
            }
            "modules" => self.write_bench_modules(),
            "resize" => {
                let mut parts = rest.split(' ').map(str::parse::<f32>);
                let (Some(Ok(width)), Some(Ok(height))) = (parts.next(), parts.next()) else {
                    return false;
                };
                window.resize(size(px(width), px(height)));
            }
            "gpu" => crate::telemetry::gpu(window.gpu_specs()),
            "mark" => crate::telemetry::mark(rest),
            "quit" => cx.quit(),
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::{new_lines, unescape};

    #[test]
    fn unescape_decodes_controls() {
        assert_eq!(unescape(r"dir\r"), "dir\r");
        assert_eq!(unescape(r"a\\b\e"), "a\\b\u{1b}");
        assert_eq!(unescape(r"type C:\data\x.txt"), r"type C:\data\x.txt");
    }

    #[test]
    fn new_lines_skips_done_and_partial() {
        assert_eq!(new_lines("a\nb\nc", 1), vec!["b".to_owned()]);
        assert_eq!(
            new_lines("a\r\nb\r\n", 0),
            vec!["a".to_owned(), "b".to_owned()]
        );
        assert_eq!(new_lines("partial", 0), Vec::<String>::new());
    }
}
