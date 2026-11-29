//! Embeds the Windows icon and version resource in `duskterm.exe`. Other targets get nothing.
//!
//! Icon resource 1 is the one GPUI loads for the window class (`load_icon` in
//! `vendor/gpui/src/platform/windows/platform.rs`); Explorer shows the first icon too. The `.rc`
//! is generated with the version written in, because each resource compiler quotes `/D` values
//! differently.

use std::path::{Path, PathBuf};

fn main() -> Result<(), String> {
    let ico = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../packaging/windows/duskterm.ico");
    println!("cargo:rerun-if-changed={}", ico.display());
    println!("cargo:rerun-if-changed=build/resource.rs");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return Ok(());
    }
    let out = PathBuf::from(std::env::var("OUT_DIR").map_err(|error| error.to_string())?);
    let rc = out.join("duskterm.rc");
    std::fs::write(&rc, resource_script(&ico, env!("CARGO_PKG_VERSION")))
        .map_err(|error| format!("writing {}: {error}", rc.display()))?;
    embed_resource::compile_for(&rc, ["duskterm"], embed_resource::NONE)
        .manifest_optional()
        .map_err(|error| format!("embedding {}: {error}", rc.display()))
}

include!("build/resource.rs");
