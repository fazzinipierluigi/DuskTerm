//! Remote file name safety.

use dt_core::files::safe_file_name;

#[test]
fn keeps_ordinary_names() {
    for name in [
        "report.txt",
        ".bashrc",
        "a b.tar.gz",
        "perché.md",
        "CONSOLE.txt",
        "com10",
    ] {
        assert_eq!(safe_file_name(name), Some(name));
    }
    assert_eq!(safe_file_name("dir/report.txt"), Some("report.txt"));
    assert_eq!(safe_file_name("C:\\temp\\report.txt"), Some("report.txt"));
}

#[test]
fn rejects_names_unsafe_on_any_platform() {
    for name in [
        "",
        ".",
        "..",
        ".. ",
        "../",
        "/",
        "a/..",
        "C:evil.exe",
        "report.txt:hidden",
        "CON",
        "con",
        "NUL.txt",
        "COM1",
        "lpt9.log",
        "AUX",
        "PRN.tar.gz",
        "foo.",
        "foo ",
        "a\u{202e}txt.exe",
        "a\u{2066}b",
        "bad\0name",
        "new\nline",
        "\u{1b}[31m",
    ] {
        assert_eq!(safe_file_name(name), None, "{name:?}");
    }
}
