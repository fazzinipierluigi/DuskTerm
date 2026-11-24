//! Process startup.

use crate::gpu_check;
use crate::pane::{PaneEvent, PaneOptions, TerminalPane};
use anyhow::{Context as _, bail};
use dt_pty::CommandSpec;
use dt_render::register_fonts;
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowOptions, px, size,
};

const USAGE: &str = "Usage: duskterm [-e COMMAND [ARGS...]]\n\nOptions:\n  -e, --command  Run a command instead of the default shell\n  -h, --help     Show this help\n  -V, --version  Show the version";

fn parse_args(
    mut args: impl Iterator<Item = String>,
) -> anyhow::Result<Option<Option<CommandSpec>>> {
    let Some(first) = args.next() else {
        return Ok(Some(None));
    };
    match first.as_str() {
        "-h" | "--help" => {
            println!("{USAGE}");
            Ok(None)
        }
        "-V" | "--version" => {
            println!("duskterm {}", env!("CARGO_PKG_VERSION"));
            Ok(None)
        }
        "-e" | "--command" => {
            let program = args.next().context("-e needs a command")?;
            Ok(Some(Some(CommandSpec::new(program, args))))
        }
        other => bail!("unknown argument: {other}\n\n{USAGE}"),
    }
}

/// Runs the application until its window closes.
///
/// # Errors
/// Returns an error for invalid arguments or when no graphics driver is available.
pub fn run() -> anyhow::Result<()> {
    crate::probe::mark("main");
    let filter = tracing_subscriber::EnvFilter::try_from_env("DUSKTERM_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    let Some(command) = parse_args(std::env::args().skip(1))? else {
        return Ok(());
    };
    gpu_check::check()?;
    gpu_check::limit_vulkan_drivers();
    gpu_check::install_panic_hook();
    crate::probe::mark("gpu_check");

    Application::new().run(move |cx: &mut App| {
        crate::probe::mark("app_ready");
        if let Err(error) = register_fonts(cx) {
            tracing::error!(%error, "continuing with system fonts");
        }
        crate::probe::mark("fonts_registered");
        let (width, height) = crate::probe::window_size().unwrap_or((1280.0, 800.0));
        let bounds = Bounds::centered(None, size(px(width), px(height)), cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            titlebar: Some(TitlebarOptions {
                title: Some("DuskTerm".into()),
                ..TitlebarOptions::default()
            }),
            app_id: Some("duskterm".to_owned()),
            window_min_size: Some(size(px(240.0), px(120.0))),
            ..WindowOptions::default()
        };
        let opened = cx.open_window(options, |window, cx| {
            let options = PaneOptions {
                command,
                ..PaneOptions::default()
            };
            let pane = cx.new(|cx| TerminalPane::new(options, window, cx));
            window
                .subscribe(&pane, cx, |_, event: &PaneEvent, window, _| match event {
                    PaneEvent::TitleChanged(title) => window.set_window_title(title),
                    PaneEvent::CloseRequested => window.remove_window(),
                    _ => {}
                })
                .detach();
            pane
        });
        if let Err(error) = opened {
            eprintln!("DuskTerm could not open a window: {error}");
            cx.quit();
            return;
        }
        crate::probe::mark("window_opened");
        cx.on_window_closed(|cx| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();
        cx.activate(true);
    });
    Ok(())
}
