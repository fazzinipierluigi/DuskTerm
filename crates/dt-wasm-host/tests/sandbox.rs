//! The example plugin in the sandbox: commands, permissions, and the limits that stop a
//! misbehaving plugin without touching the host.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_wasm_host::{Action, LoadedPlugin, Permission, PluginError, PluginHost};
use std::path::PathBuf;

fn install(manifest: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!(
        "dt-plugin-{}-{}",
        std::process::id(),
        manifest.len()
    ));
    std::fs::create_dir_all(&dir).unwrap();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    std::fs::copy(fixtures.join("hello.wasm"), dir.join("plugin.wasm")).unwrap();
    std::fs::write(dir.join("plugin.toml"), manifest).unwrap();
    dir
}

const FULL: &str = r#"name = "hello"
version = "0.1.0"
permissions = ["terminal-input", "terminal-output"]
"#;

#[test]
fn commands_run_and_return_actions() {
    let host = PluginHost::new().unwrap();
    let mut plugin = LoadedPlugin::load(&host, &install(FULL), &Permission::ALL).unwrap();
    let ids: Vec<String> = plugin
        .commands()
        .unwrap()
        .into_iter()
        .map(|c| c.id)
        .collect();
    assert_eq!(ids, ["hello.greet", "hello.spin", "hello.hog"]);
    assert!(matches!(
        plugin.run_command("hello.greet").unwrap(),
        Action::TypeText(text) if text == "echo hello from a plugin"
    ));
    assert!(matches!(
        plugin.on_output("an error here").unwrap(),
        Action::Notify(_)
    ));
    assert!(matches!(
        plugin.on_output("all good").unwrap(),
        Action::None
    ));
}

#[test]
fn permissions_are_enforced() {
    let host = PluginHost::new().unwrap();
    let manifest = "name = \"hello\"\nversion = \"0.1.0\"\n";
    let mut plugin = LoadedPlugin::load(&host, &install(manifest), &Permission::ALL).unwrap();
    assert!(matches!(
        plugin.run_command("hello.greet"),
        Err(PluginError::Denied(_))
    ));
    assert!(matches!(
        plugin.on_output("error"),
        Err(PluginError::Denied(_))
    ));
}

#[test]
fn a_runaway_plugin_is_stopped() {
    let host = PluginHost::new().unwrap();
    let mut plugin = LoadedPlugin::load(
        &host,
        &install(&format!("{FULL}\n# spin\n")),
        &Permission::ALL,
    )
    .unwrap();
    assert!(matches!(
        plugin.run_command("hello.spin"),
        Err(PluginError::Crashed(reason)) if reason == "it ran too long"
    ));
    // After a trap the instance is not trusted again.
    assert!(matches!(plugin.commands(), Err(PluginError::Stopped)));
}

#[test]
fn memory_is_capped() {
    let host = PluginHost::new().unwrap();
    let mut plugin = LoadedPlugin::load(
        &host,
        &install(&format!("{FULL}\n# memory test\n")),
        &Permission::ALL,
    )
    .unwrap();
    assert!(matches!(
        plugin.run_command("hello.hog"),
        Err(PluginError::Crashed(_))
    ));
}

#[test]
fn a_bad_component_is_refused() {
    let host = PluginHost::new().unwrap();
    let dir = install(&format!("{FULL}\n# bad component\n"));
    std::fs::write(dir.join("plugin.wasm"), b"\0asm not really").unwrap();
    assert!(matches!(
        LoadedPlugin::load(&host, &dir, &Permission::ALL),
        Err(PluginError::Load(_))
    ));
}

#[test]
fn installed_lists_plugin_directories() {
    let dir = install(&format!("{FULL}\n# listing\n"));
    let root = dir.parent().unwrap();
    assert!(dt_wasm_host::installed(root).contains(&dir));
}
