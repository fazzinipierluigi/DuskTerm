//! `DuskTerm` application.
#![allow(
    clippy::option_option,
    reason = "outer None means running, inner None means no exit code"
)]

#[cfg(feature = "ai")]
mod ai;
mod app;
#[cfg(feature = "docker")]
mod containers;
mod extras;
#[cfg(feature = "harness")]
mod harness;
#[cfg(feature = "harness")]
mod harness_panel;

/// Opens a URL in the system's browser or file manager. Real-key flows have no browser, so the
/// `DUSKTERM_TEST_OPEN_URL` hook records the URL in a file instead.
pub(crate) fn open_external(url: &str, cx: &gpui::App) {
    match crate::test_hooks::var("DUSKTERM_TEST_OPEN_URL") {
        Some(path) => {
            let _ = std::fs::write(path, url);
        }
        None => cx.open_url(url),
    }
}
mod backend;
#[cfg(feature = "bench-telemetry")]
pub mod bench_pty;
pub mod bridge;
mod chrome;
mod color_picker;
mod connection_bar;
mod file_watch;
mod fonts;
pub mod gpu_check;
mod group_editor;
mod icons;
mod ime;
#[cfg(feature = "tabby-import")]
mod import;
#[cfg(feature = "tabby-import")]
mod import_keychain;
mod keys;
mod layout_probe;
#[cfg(any(feature = "ssh", feature = "telnet", feature = "serial"))]
mod login_tee;
mod message_box;
pub mod modules;
mod palette;
pub mod pane;
mod pane_bar;
#[cfg(feature = "save-output")]
mod pane_log;
#[cfg(feature = "wasm")]
mod plugins;
mod probe;
mod profile_editor;
mod profile_launcher;
mod profiles_page;
mod quake;
mod resize_settle;
mod secret_env;
mod selector;
#[cfg(feature = "serial")]
mod serial;
mod settings;
mod settings_model;
mod settings_ui;
#[cfg(feature = "sftp")]
mod sftp;
#[cfg(feature = "sftp")]
mod sftp_edit;
#[cfg(any(feature = "sftp", feature = "updater"))]
mod sftp_format;
#[cfg(feature = "sftp")]
mod sftp_panel;
#[cfg(feature = "ssh")]
mod ssh;
#[cfg(all(
    feature = "ssh",
    any(feature = "stats", feature = "tmux", feature = "docker")
))]
mod ssh_exec;
#[cfg(feature = "ssh")]
mod ssh_jump;
#[cfg(feature = "ssh")]
mod ssh_prompt;
mod start_page;
#[cfg(feature = "stats")]
mod stats_bar;
#[cfg(feature = "stats")]
mod stats_editor;
#[cfg(feature = "auto-sudo")]
mod sudo;
#[cfg(feature = "sync")]
mod sync_ui;
mod tab_bar;
mod tab_menu;
mod telemetry;
#[cfg(feature = "telnet")]
mod telnet;
mod test_hooks;
mod text_area;
mod text_field;
mod theme_editor;
#[cfg(feature = "tmux")]
mod tmux;
#[cfg(feature = "tmux")]
mod tmux_control;
mod ui_font;
#[cfg(feature = "updater")]
mod updater_ui;
#[cfg(feature = "vault")]
mod vault;
mod welcome;
mod window_memory;
pub mod workspace;
#[cfg(feature = "zmodem")]
mod zmodem;

pub use app::run;

/// The Windows resource script `build.rs` embeds.
#[cfg(test)]
mod resource_script_tests {
    use std::path::Path;

    include!("../build/resource.rs");

    #[test]
    fn resource_version_ignores_prerelease() {
        let script = resource_script(Path::new("C:\\icons\\duskterm.ico"), "0.2.1-rc1");
        assert!(script.contains("FILEVERSION 0,2,1,0"), "{script}");
        assert!(script.contains("PRODUCTVERSION 0,2,1,0"), "{script}");
        assert!(
            script.contains("VALUE \"FileVersion\", \"0.2.1-rc1\""),
            "{script}"
        );
        assert!(
            script.contains("1 ICON \"C:/icons/duskterm.ico\""),
            "{script}"
        );
    }
}
