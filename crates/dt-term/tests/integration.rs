//! Shell integration, hyperlinks and untrusted OSC input.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::assert_is_empty)]

use dt_term::{TermEvent, Terminal, TerminalConfig};

fn term() -> Terminal {
    Terminal::new(TerminalConfig {
        cols: 40,
        rows: 6,
        scrollback: 100,
    })
}

#[test]
fn osc_133_builds_command_block() {
    let mut t = term();
    t.feed(b"\x1b]133;A\x07$ \x1b]133;B\x07ls -la\r\n\x1b]133;C\x07file-a\r\nfile-b\r\n\x1b]133;D;3\x07");
    let events = t.take_events();
    assert!(events.contains(&TermEvent::Prompt));
    assert!(events.contains(&TermEvent::CommandStart));
    assert!(events.contains(&TermEvent::CommandEnd { exit: Some(3) }));
    let block = t.last_command_block().unwrap();
    assert_eq!(block.command, "ls -la");
    assert_eq!(block.output, "file-a\nfile-b");
    assert_eq!(block.exit, Some(3));
    assert!(block.duration.is_some());
}

#[test]
fn osc_7_reports_cwd() {
    let mut t = term();
    t.feed(b"\x1b]7;file://host/home/me/my%20dir\x07");
    assert_eq!(
        t.take_events(),
        [TermEvent::Cwd("/home/me/my dir".to_owned())]
    );
    t.feed(b"\x1b]7;https://evil.example/x\x07");
    assert!(t.take_events().is_empty());
}

/// Tabby's way: `OSC 1337 ; CurrentDir=<path>`, as iTerm2 defines it.
#[test]
fn osc_1337_current_dir_reports_cwd() {
    let mut t = term();
    t.feed(b"\x1b]1337;CurrentDir=/srv/my app\x07");
    assert_eq!(t.take_events(), [TermEvent::Cwd("/srv/my app".to_owned())]);
    // Other 1337 commands and relative paths are ignored.
    t.feed(b"\x1b]1337;SetMark\x07\x1b]1337;CurrentDir=relative\x07");
    assert!(t.take_events().is_empty());
}

#[test]
fn osc_8_links_cells() {
    let mut t = term();
    t.feed(b"a\x1b]8;;https://example.com/x\x07link\x1b]8;;\x07b");
    assert_eq!(t.hyperlink_at(t.point_at(0, 0)), None);
    assert_eq!(
        t.hyperlink_at(t.point_at(1, 0)),
        Some("https://example.com/x")
    );
    assert_eq!(
        t.hyperlink_at(t.point_at(4, 0)),
        Some("https://example.com/x")
    );
    assert_eq!(t.hyperlink_at(t.point_at(5, 0)), None);
}

#[test]
fn osc_8_rejects_unsafe_scheme() {
    let mut t = term();
    for uri in [
        "javascript:alert(1)",
        "ssh://host",
        "x-scheme://open",
        "HTTP",
    ] {
        t.feed(format!("\x1b]8;;{uri}\x07z\x1b]8;;\x07\r").as_bytes());
        assert_eq!(t.hyperlink_at(t.point_at(0, 0)), None, "{uri}");
    }
    t.feed(b"\x1b]8;;FILE:///tmp/a\x07z\x1b]8;;\x07");
    assert_eq!(t.hyperlink_at(t.point_at(0, 0)), Some("FILE:///tmp/a"));
}

#[test]
fn osc_9_4_reports_progress() {
    let mut t = term();
    t.feed(b"\x1b]9;4;1;42\x07\x1b]9;4;9;500\x07");
    assert_eq!(
        t.take_events(),
        [TermEvent::Progress {
            state: 1,
            percent: 42
        }]
    );
}

#[test]
fn osc_52_is_ignored() {
    let mut t = term();
    t.feed(b"\x1b]52;c;c2VjcmV0\x07\x1b]52;c;?\x07");
    assert!(t.take_events().is_empty());
    assert!(t.take_replies().is_empty());
}

#[test]
fn title_query_gets_no_reply() {
    let mut t = term();
    t.feed(b"\x1b]2;rm -rf ~\x07\x1b[21t\x1b[20t");
    assert!(t.take_replies().is_empty());
}

#[test]
fn osc9_and_osc777_become_notifications() {
    let mut t = term();
    t.feed(b"\x1b]9;done\x07");
    t.feed(b"\x1b]777;notify;Title;Body\x1b\\");
    // Semicolons in the text stay; a body without a title is still a notification.
    t.feed(b"\x1b]9;a;b c\x07\x1b]777;notify;Only title\x07");
    assert_eq!(
        t.take_events(),
        [
            TermEvent::Notify {
                title: String::new(),
                body: "done".to_owned()
            },
            TermEvent::Notify {
                title: "Title".to_owned(),
                body: "Body".to_owned()
            },
            TermEvent::Notify {
                title: String::new(),
                body: "a;b c".to_owned()
            },
            TermEvent::Notify {
                title: "Only title".to_owned(),
                body: String::new()
            },
        ]
    );
    // ConEmu's numeric OSC 9 commands (progress, sleep, ...) are not notifications, nor are
    // empty ones, other OSC 777 verbs, or control characters.
    t.feed(b"\x1b]9;4;1;42\x07\x1b]9;1;100\x07\x1b]9;\x07\x1b]777;precmd\x07\x1b]777;notify;;\x07");
    let events = t.take_events();
    assert!(
        events
            .iter()
            .all(|e| !matches!(e, TermEvent::Notify { .. })),
        "{events:?}"
    );
    t.feed(b"\x1b]777;notify;T\x1bx;B\x07");
    t.feed("\x1b]9;caf\u{e9} \u{1b}[31mred\x07".as_bytes());
    for event in t.take_events() {
        if let TermEvent::Notify { title, body } = event {
            assert!(!title.chars().chain(body.chars()).any(char::is_control));
        }
    }
}
