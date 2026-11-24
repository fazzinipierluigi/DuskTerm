//! Login scripts, as Tabby's `LoginScriptProcessor`: per output chunk, in order.
#![allow(clippy::unwrap_used, clippy::assert_is_empty)]

use dt_config::LoginScript;
use dt_core::login_scripts::LoginScriptRunner;

fn script(expect: &str, send: &str) -> LoginScript {
    LoginScript {
        expect: expect.to_owned(),
        send: send.to_owned(),
        regex: false,
        optional: false,
    }
}

fn texts(sent: Vec<Vec<u8>>) -> Vec<String> {
    sent.into_iter()
        .map(|bytes| String::from_utf8(bytes).unwrap())
        .collect()
}

#[test]
fn leading_scripts_without_expect_run_at_once() {
    let mut runner = LoginScriptRunner::new(&[
        script("", "first"),
        script("", "second"),
        script("$ ", "later"),
        script("", "never"),
    ]);
    assert_eq!(texts(runner.start()), ["first\n", "second\n"]);
    assert_eq!(texts(runner.feed(b"user@host $ ")), ["later\n"]);
    assert_eq!(texts(runner.feed(b"anything")), Vec::<String>::new());
}

#[test]
fn scripts_run_in_order_and_a_required_one_blocks() {
    let mut runner = LoginScriptRunner::new(&[script("login:", "dusk"), script("Password:", "pw")]);
    assert!(runner.feed(b"Password:").is_empty());
    assert_eq!(texts(runner.feed(b"login: ")), ["dusk\n"]);
    assert_eq!(texts(runner.feed(b"Password: ")), ["pw\n"]);
    assert!(runner.feed(b"login: Password:").is_empty());
}

#[test]
fn several_scripts_can_match_one_chunk() {
    let mut runner = LoginScriptRunner::new(&[script("a", "1"), script("b", "2")]);
    assert_eq!(texts(runner.feed(b"a b")), ["1\n", "2\n"]);
}

#[test]
fn optional_scripts_are_dropped_when_a_chunk_does_not_match() {
    let mut optional = script("Banner", "skip");
    optional.optional = true;
    let mut runner = LoginScriptRunner::new(&[optional, script("$ ", "ls")]);
    assert_eq!(texts(runner.feed(b"$ ")), ["ls\n"]);
}

#[test]
fn regex_scripts_match_case_sensitively() {
    let mut regex = script(r"[Pp]ass\w+:", "pw");
    regex.regex = true;
    let mut runner = LoginScriptRunner::new(&[regex]);
    assert!(runner.feed(b"PASSWORD:").is_empty());
    assert_eq!(texts(runner.feed(b"Password:")), ["pw\n"]);
}

#[test]
fn matching_is_per_chunk() {
    let mut runner = LoginScriptRunner::new(&[script("login:", "dusk")]);
    assert!(runner.feed(b"log").is_empty());
    assert!(runner.feed(b"in:").is_empty());
}

#[test]
fn escapes_are_processed_as_tabby() {
    // `\xNN`, `\uNNNN`, the C escapes, and any other `\X` becomes `X`. Plain expects too.
    let mut runner = LoginScriptRunner::new(&[script(r"\x41", r"a\tb\x1b\u00e9\q\\")]);
    assert_eq!(texts(runner.feed(b"A")), ["a\tb\u{1b}\u{e9}q\\\n"]);
}

#[test]
fn an_invalid_regex_is_skipped() {
    let mut broken = script("(", "x");
    broken.regex = true;
    let mut runner = LoginScriptRunner::new(&[broken, script("ok", "y")]);
    assert_eq!(texts(runner.feed(b"ok")), ["y\n"]);
}
