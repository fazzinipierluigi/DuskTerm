//! Contents of the Windows benchmark bundle.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::fs;
use std::path::Path;
use xtask::bundle::build_bundle;

fn write(root: &Path, path: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, b"data").unwrap();
}

fn repo(name: &str, with_script: bool) -> std::path::PathBuf {
    let root = std::env::temp_dir().join(format!("dt-bundle-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&root);
    for file in [
        "spikes/common/Cargo.toml",
        "spikes/common/src/lib.rs",
        "spikes/common/target/release/big.bin",
        "spikes/term-core/Cargo.toml",
        "spikes/gui-gpui/Cargo.toml",
        "spikes/gui-gpui/Cargo.lock",
        "spikes/gui-gpui/src/main.rs",
        "spikes/gui-gpui/vendor/xattr/Cargo.toml",
        "spikes/gui-gpui/target/release/spike.exe",
        "docs/benchmarks/windows-checklist.md",
        "docs/benchmarks/secret.env",
    ] {
        write(&root, file);
    }
    if with_script {
        write(&root, "spikes/windows-bench/run.ps1");
    }
    root
}

#[test]
fn bundle_has_sources_and_no_build_output() {
    let root = repo("ok", true);
    let out = root.join("dist/bundle.zip");
    let names = build_bundle(&root, &out).unwrap();
    assert!(names.contains(&"run.ps1".to_owned()));
    assert!(names.contains(&"windows-checklist.md".to_owned()));
    assert!(names.contains(&"spikes/gui-gpui/src/main.rs".to_owned()));
    assert!(names.contains(&"spikes/gui-gpui/vendor/xattr/Cargo.toml".to_owned()));
    assert!(names.iter().all(|name| !name.contains("target/")));
    assert!(names.iter().all(|name| !name.contains("secret")));
    let archive = zip::ZipArchive::new(fs::File::open(out).unwrap()).unwrap();
    assert_eq!(archive.len(), names.len());
}

#[test]
fn missing_script_fails_without_output() {
    let root = repo("missing", false);
    let out = root.join("dist/bundle.zip");
    assert!(build_bundle(&root, &out).is_err());
    assert!(!out.exists());
}
