//! Paste safety.

use dt_core::paste::prepare_paste;

#[test]
fn paste_strips_bracket_terminator() {
    let prepared = prepare_paste("safe\x1b[201~; rm -rf ~\x1b[200~", true);
    assert_eq!(prepared.bytes, b"\x1b[200~safe; rm -rf ~\x1b[201~");
    let nested = prepare_paste("a\x1b[20\x1b[201~1~b", true);
    assert_eq!(nested.bytes, b"\x1b[200~ab\x1b[201~");
    let c1 = prepare_paste("a\u{9b}201~b", true);
    assert_eq!(c1.bytes, b"\x1b[200~ab\x1b[201~");
}

#[test]
fn multiline_paste_needs_confirmation() {
    assert!(prepare_paste("one\ntwo", true).needs_confirmation);
    assert!(prepare_paste("one\r\ntwo", false).needs_confirmation);
    assert!(prepare_paste("command\n", false).needs_confirmation);
    assert!(!prepare_paste("command\n", true).needs_confirmation);
    assert!(!prepare_paste("single line", false).needs_confirmation);
}

#[test]
fn unbracketed_paste_uses_cr() {
    assert_eq!(prepare_paste("a\nb\r\nc\rd", false).bytes, b"a\rb\rc\rd");
}

#[test]
fn paste_strips_control_bytes() {
    assert_eq!(
        prepare_paste("touch PWNED\x0f", false).bytes,
        b"touch PWNED"
    );
    assert_eq!(
        prepare_paste("a\x1bb\u{9b}c\x03d\x7fe", false).bytes,
        b"abcde"
    );
    assert_eq!(prepare_paste("a\tb", false).bytes, b"a\tb");
}

#[test]
fn trim_whitespace() {
    use dt_core::paste::transform_paste;
    assert_eq!(transform_paste("  ls -la \n", false, true), "ls -la");
    assert_eq!(transform_paste("  ls -la \n", false, false), "  ls -la \n");
}

#[test]
fn replace_line_breaks() {
    use dt_core::paste::transform_paste;
    assert_eq!(transform_paste("a\r\nb\nc\rd", true, false), "a b c d");
    assert_eq!(transform_paste("\na\nb\n", true, true), "a b");
}
