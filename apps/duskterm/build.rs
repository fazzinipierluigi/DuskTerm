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

/// The resource script: icon 1 and a version block for `version` (`X.Y.Z`).
fn resource_script(ico: &Path, version: &str) -> String {
    let mut numbers = version
        .split('.')
        .map(|part| part.parse::<u16>().unwrap_or(0));
    let [major, minor, patch] = [(); 3].map(|()| numbers.next().unwrap_or(0));
    // Forward slashes need no escaping in an `.rc` string, and every compiler accepts them.
    let ico = ico.display().to_string().replace('\\', "/");
    format!(
        r#"1 ICON "{ico}"

1 VERSIONINFO
FILEVERSION {major},{minor},{patch},0
PRODUCTVERSION {major},{minor},{patch},0
FILEOS 0x40004
FILETYPE 0x1
BEGIN
  BLOCK "StringFileInfo"
  BEGIN
    BLOCK "040904B0"
    BEGIN
      VALUE "CompanyName", "DuskTerm"
      VALUE "FileDescription", "DuskTerm"
      VALUE "FileVersion", "{version}"
      VALUE "InternalName", "duskterm"
      VALUE "LegalCopyright", "MIT License"
      VALUE "OriginalFilename", "duskterm.exe"
      VALUE "ProductName", "DuskTerm"
      VALUE "ProductVersion", "{version}"
    END
  END
  BLOCK "VarFileInfo"
  BEGIN
    VALUE "Translation", 0x409, 1200
  END
END
"#
    )
}
