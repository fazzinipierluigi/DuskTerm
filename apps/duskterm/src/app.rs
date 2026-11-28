//! Process startup.

use crate::gpu_check;
use crate::workspace::Workspace;
use anyhow::{Context as _, bail};
use dt_pty::CommandSpec;
use dt_render::register_fonts;
use gpui::{
    App, AppContext, Application, Bounds, TitlebarOptions, WindowBounds, WindowDecorations,
    WindowOptions, px, size,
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
            #[cfg(feature = "tabby-import")]
            println!("{}", crate::import::USAGE);
            #[cfg(feature = "vault")]
            println!("{}", crate::vault::USAGE);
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

/// How every window of the app opens, at `bounds`: the first one, and each one a pane dragged out
/// of a window opens.
pub(crate) fn window_options(bounds: WindowBounds) -> WindowOptions {
    let (min_width, min_height) = crate::window_memory::MIN_SIZE;
    WindowOptions {
        window_bounds: Some(bounds),
        titlebar: Some(TitlebarOptions {
            title: Some("DuskTerm".into()),
            // Without it GPUI's Windows window keeps the system caption and frame.
            appears_transparent: crate::chrome::hides_system_title_bar(crate::chrome::Os::current()),
            ..TitlebarOptions::default()
        }),
        app_id: Some("duskterm".to_owned()),
        window_min_size: Some(size(px(min_width), px(min_height))),
        // DuskTerm draws Tabby's thin frame. Compositors without server decorations need it.
        window_decorations: Some(WindowDecorations::Client),
        ..WindowOptions::default()
    }
}

/// Runs the application until its last window closes.
///
/// # Errors
/// Returns an error for invalid arguments or when no graphics driver is available.
pub fn run() -> anyhow::Result<()> {
    crate::probe::mark("main");
    let filter = tracing_subscriber::EnvFilter::try_from_env("DUSKTERM_LOG")
        .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn,zbus=error"));
    tracing_subscriber::fmt()
        .with_env_filter(filter)
        .with_writer(std::io::stderr)
        .init();
    crate::telemetry::start();
    #[cfg(any(feature = "tabby-import", feature = "vault"))]
    {
        let args: Vec<String> = std::env::args().skip(1).collect();
        #[cfg(feature = "tabby-import")]
        if let Some(result) = crate::import::run_cli(&args) {
            return result;
        }
        #[cfg(feature = "vault")]
        if let Some(result) = crate::vault::run_cli(&args) {
            return result;
        }
    }
    let Some(command) = parse_args(std::env::args().skip(1))? else {
        return Ok(());
    };
    gpu_check::check()?;
    gpu_check::limit_vulkan_drivers();
    gpu_check::install_panic_hook();
    crate::probe::mark("gpu_check");
    // GPUI marks the steps of its platform setup (Windows: dwrite_factory, dxgi_factory,
    // adapters_enumerated, d3d_device, system_fonts on its own thread, text_system; later
    // dcomp_device for the first window) through this hook.
    #[cfg(feature = "bench-probe")]
    gpui::set_startup_mark_hook(crate::probe::mark);

    // The platform: on Windows OLE, the DirectX devices (adapter choice included) and the
    // DirectWrite text system with the system font collection.
    let application = Application::new().with_assets(crate::icons::Icons);
    crate::probe::mark("gpu_device");
    application.run(move |cx: &mut App| {
        crate::probe::mark("app_ready");
        if let Err(error) = register_fonts(cx) {
            tracing::error!(%error, "continuing with system fonts");
        }
        crate::probe::mark("fonts_registered");
        // A benchmark asks for an exact size; otherwise the window opens as it last closed.
        let window_bounds = crate::probe::window_size().map_or_else(
            || {
                let session = dt_config::config_dir().join(crate::workspace::SESSION_FILE);
                crate::window_memory::initial_bounds(Some(&session), cx)
            },
            |(width, height)| {
                WindowBounds::Windowed(Bounds::centered(None, size(px(width), px(height)), cx))
            },
        );
        crate::probe::mark("window_bounds");
        let options = window_options(window_bounds);
        let opened = cx.open_window(options, |window, cx| {
            cx.new(|cx| Workspace::new(command, window, cx))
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
