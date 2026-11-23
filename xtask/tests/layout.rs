//! Guards the workspace layout defined in the Phase 0 design, Appendix A.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::path::{Path, PathBuf};

const CORE_CRATES: &[&str] = &[
    "dt-core",
    "dt-term",
    "dt-pty",
    "dt-render",
    "dt-ui",
    "dt-config",
    "dt-secrets",
    "dt-module-api",
    "dt-plugin-wasm",
];

const MODULES: &[&str] = &[
    "ssh",
    "sftp",
    "telnet",
    "serial",
    "zmodem",
    "quake",
    "linkifier",
    "quick-cmds",
    "save-output",
    "highlight",
    "title-control",
    "workspaces",
    "background",
    "docker",
    "search-web",
    "auto-sudo",
    "ai",
    "mcp-server",
    "sync-gist",
    "tabby-import",
    "vault",
    "updater",
];

fn root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("xtask lives inside the workspace")
        .to_path_buf()
}

#[test]
fn workspace_contains_all_spec_crates() {
    let root = root();
    let mut expected: Vec<PathBuf> = CORE_CRATES
        .iter()
        .map(|name| Path::new("crates").join(name))
        .collect();
    expected.extend(
        MODULES
            .iter()
            .map(|name| Path::new("crates/modules").join(name)),
    );
    expected.push(PathBuf::from("apps/duskterm"));
    expected.push(PathBuf::from("xtask"));

    let missing: Vec<_> = expected
        .iter()
        .filter(|path| !root.join(path).join("Cargo.toml").is_file())
        .collect();
    assert!(missing.is_empty(), "missing crates: {missing:?}");
}

#[test]
fn spikes_are_excluded_from_workspace() {
    let manifest = std::fs::read_to_string(root().join("Cargo.toml")).unwrap();
    let manifest: toml::Table = manifest.parse().unwrap();
    let workspace = manifest["workspace"].as_table().unwrap();
    let excluded = workspace["exclude"].as_array().unwrap();
    assert!(excluded.iter().any(|path| path.as_str() == Some("spikes")));
    let members = workspace["members"].as_array().unwrap();
    assert!(
        members
            .iter()
            .all(|path| !path.as_str().unwrap().starts_with("spikes"))
    );
}
