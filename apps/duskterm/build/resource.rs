// Shared by build.rs and the test in src/lib.rs (`resource_script_tests`).

/// The resource script: icon 1 and a version block for `version` (`X.Y.Z`, or a pre-release
/// such as `X.Y.Z-rc1`, whose numeric version is `X.Y.Z`).
fn resource_script(ico: &Path, version: &str) -> String {
    let release = version.split_once('-').map_or(version, |(release, _)| release);
    let mut numbers = release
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
