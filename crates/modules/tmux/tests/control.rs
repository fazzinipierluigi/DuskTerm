//! tmux control mode: the notification parser and the command encoder.
#![allow(clippy::unwrap_used)]

use dt_mod_tmux::control::{
    ControlCommand, ControlParser, Notification, WindowInfo, command, parse_window_line, repaint,
};

/// A recorded `tmux -C attach` stream (tmux 3.8), with lines of every kind.
const STREAM: &[u8] = b"%begin 1795723277 320 0\n%end 1795723277 320 0\n\
%session-changed $0 work\n\
%output %1 \\033[?2004h[root@x /]# \n\
%begin 1795723277 322 1\n\
@0 1 %0 8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1} first\n\
@1 0 %2 b25f,80x24,0,0,2 second one\n\
%end 1795723277 322 1\n\
%layout-change @0 f91d,120x40,0,0{60x40,0,0,0,59x40,61,0,1} f91d,120x40,0,0{60x40,0,0,0,59x40,61,0,1} -\n\
%window-pane-changed @1 %3\n\
%begin 1795723279 326 1\nparse error: unknown command: bogus-cmd\n%error 1795723279 326 1\n\
%extended-output %0 12 : ls\\015\\012\n\
%session-window-changed $0 @2\n%window-add @2\n%window-renamed @2 my name\n%window-close @2\n\
%pause %0\n%continue %0\n%pane-mode-changed %4\n%sessions-changed\n%session-renamed $0 renamed\n\
%unlinked-window-add @9\n%exit\n";

fn parse_all(chunks: &[&[u8]]) -> Vec<Notification> {
    let mut parser = ControlParser::new();
    chunks.iter().flat_map(|chunk| parser.feed(chunk)).collect()
}

#[test]
fn parses_begin_end_blocks() {
    let got = parse_all(&[b"%begin 1700 7 1\nline one\nline two\n%end 1700 7 1\n"]);
    assert_eq!(
        got,
        vec![
            Notification::Begin {
                time: 1700,
                number: 7,
                flags: 1
            },
            Notification::End {
                time: 1700,
                number: 7,
                flags: 1,
                lines: vec!["line one".to_owned(), "line two".to_owned()],
            },
        ]
    );
    let got = parse_all(&[b"%begin 1 8 1\nbad\n%error 1 8 1\n"]);
    assert_eq!(
        got[1],
        Notification::Error {
            time: 1,
            number: 8,
            flags: 1,
            lines: vec!["bad".to_owned()],
        }
    );
    // A `%end` of another command does not close the block: its line is reply text.
    let got = parse_all(&[b"%begin 1 9 1\n%end 1 3 1\n%end 1 9 1\n"]);
    assert_eq!(got.len(), 2);
    assert!(
        matches!(&got[1], Notification::End { number: 9, lines, .. } if lines == &["%end 1 3 1"])
    );
}

#[test]
fn output_unescapes_octal() {
    let got = parse_all(&[b"%output %3 a\\033[1mb\\134\n"]);
    assert_eq!(
        got,
        vec![Notification::Output {
            pane: 3,
            data: b"a\x1b[1mb\\".to_vec()
        }]
    );
    // A backslash not followed by three octal digits is kept as it is.
    let got = parse_all(&[b"%output %0 x\\9y\\01\n"]);
    assert_eq!(
        got,
        vec![Notification::Output {
            pane: 0,
            data: b"x\\9y\\01".to_vec()
        }]
    );
    let got = parse_all(&[b"%extended-output %5 40 : hi\\015\\012\n"]);
    assert_eq!(
        got,
        vec![Notification::ExtendedOutput {
            pane: 5,
            age_ms: 40,
            data: b"hi\r\n".to_vec()
        }]
    );
}

#[test]
fn window_and_layout_notifications_parse() {
    let got = parse_all(&[STREAM]);
    let want = vec![
        Notification::Begin {
            time: 1_795_723_277,
            number: 320,
            flags: 0,
        },
        Notification::End {
            time: 1_795_723_277,
            number: 320,
            flags: 0,
            lines: vec![],
        },
        Notification::SessionChanged {
            session: 0,
            name: "work".to_owned(),
        },
        Notification::Output {
            pane: 1,
            data: b"\x1b[?2004h[root@x /]# ".to_vec(),
        },
        Notification::Begin {
            time: 1_795_723_277,
            number: 322,
            flags: 1,
        },
        Notification::End {
            time: 1_795_723_277,
            number: 322,
            flags: 1,
            lines: vec![
                "@0 1 %0 8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1} first".to_owned(),
                "@1 0 %2 b25f,80x24,0,0,2 second one".to_owned(),
            ],
        },
        Notification::LayoutChange {
            window: 0,
            layout: "f91d,120x40,0,0{60x40,0,0,0,59x40,61,0,1}".to_owned(),
        },
        Notification::WindowPaneChanged { window: 1, pane: 3 },
        Notification::Begin {
            time: 1_795_723_279,
            number: 326,
            flags: 1,
        },
        Notification::Error {
            time: 1_795_723_279,
            number: 326,
            flags: 1,
            lines: vec!["parse error: unknown command: bogus-cmd".to_owned()],
        },
        Notification::ExtendedOutput {
            pane: 0,
            age_ms: 12,
            data: b"ls\r\n".to_vec(),
        },
        Notification::SessionWindowChanged {
            session: 0,
            window: 2,
        },
        Notification::WindowAdd(2),
        Notification::WindowRenamed {
            window: 2,
            name: "my name".to_owned(),
        },
        Notification::WindowClose(2),
        Notification::Pause(0),
        Notification::Continue(0),
        Notification::PaneModeChanged(4),
        Notification::SessionsChanged,
        Notification::SessionRenamed("renamed".to_owned()),
        Notification::Unknown("%unlinked-window-add @9".to_owned()),
        Notification::Exit(None),
    ];
    assert_eq!(got, want);
    assert_eq!(
        parse_all(&[b"%exit detached\r\n"]),
        vec![Notification::Exit(Some("detached".to_owned()))]
    );
    // `tmux -CC` wraps the stream in a DCS: the start is dropped, the end ends the stream.
    assert_eq!(
        parse_all(&[b"\x1bP1000p%window-add @4\n\x1b\\"]),
        vec![Notification::WindowAdd(4)]
    );
    let lines = [
        "@0 1 %0 8205,80x24,0,0{40x24,0,0,0,39x24,41,0,1} first",
        "@1 0 %2 b25f,80x24,0,0,2 second one",
    ];
    assert_eq!(
        parse_window_line(lines[1]),
        Some(WindowInfo {
            window: 1,
            active: false,
            pane: 2,
            layout: "b25f,80x24,0,0,2".to_owned(),
            name: "second one".to_owned(),
        })
    );
    assert!(parse_window_line(lines[0]).is_some_and(|info| info.active));
    assert_eq!(parse_window_line("garbage"), None);
}

#[test]
fn a_captured_screen_is_drawn_from_the_top() {
    // A pane's screen as tmux holds it, wrapped lines joined, so it wraps again at this pane's
    // width.
    assert_eq!(
        command(ControlCommand::CapturePane(3)),
        b"capture-pane -p -e -J -t %3\n"
    );
    // tmux's pane can be taller than this one (the pane bar takes a row): its blank rows at the
    // bottom are not written, so they cannot scroll the top rows out of the screen, and the
    // spaces `-J` keeps at line ends cannot wrap a line.
    let mut screen = vec!["[root@x /]# echo hi   ".to_owned(), "hi".to_owned()];
    screen.extend(std::iter::repeat_n(String::new(), 38));
    screen.push("   ".to_owned());
    assert_eq!(
        repaint(&screen, Some((12, 2))),
        b"\x1b[0m\x1b[H\x1b[2J\x1b[0m[root@x /]# echo hi\r\n\x1b[0mhi\x1b[0m\x1b[3;13H"
    );
    // Colors at a line's end are kept.
    let colored = ["\x1b[44m  \x1b[0m".to_owned()];
    assert_eq!(
        repaint(&colored, None),
        b"\x1b[0m\x1b[H\x1b[2J\x1b[0m\x1b[44m  \x1b[0m\x1b[0m"
    );
}

#[test]
fn a_pane_breaks_out_or_joins_another_window() {
    assert_eq!(command(ControlCommand::BreakPane(3)), b"break-pane -s %3\n");
    assert_eq!(
        command(ControlCommand::JoinPane { pane: 3, target: 8 }),
        b"join-pane -h -s %3 -t %8\n"
    );
}

#[test]
fn commands_encode() {
    assert_eq!(
        command(ControlCommand::SendKeys {
            pane: 1,
            bytes: b"a\r".to_vec()
        }),
        b"send-keys -t %1 -H 61 0d\n"
    );
    assert_eq!(
        command(ControlCommand::Resize {
            cols: 120,
            rows: 40
        }),
        b"refresh-client -C 120x40\n"
    );
    assert_eq!(
        command(ControlCommand::SelectPane(4)),
        b"select-pane -t %4\n"
    );
    assert_eq!(
        command(ControlCommand::SelectWindow(2)),
        b"select-window -t @2\n"
    );
    assert_eq!(command(ControlCommand::NewWindow), b"new-window\n");
    assert_eq!(
        command(ControlCommand::SplitPane {
            pane: 3,
            vertical: true
        }),
        b"split-window -h -t %3\n"
    );
    assert_eq!(
        command(ControlCommand::SplitPane {
            pane: 3,
            vertical: false
        }),
        b"split-window -v -t %3\n"
    );
    assert_eq!(command(ControlCommand::KillPane(3)), b"kill-pane -t %3\n");
    // A pane dragged onto another: docked beside it, before or after, or swapped with it.
    assert_eq!(
        command(ControlCommand::MovePane {
            pane: 1,
            target: 4,
            vertical: true,
            before: true
        }),
        b"move-pane -h -b -s %1 -t %4\n"
    );
    assert_eq!(
        command(ControlCommand::MovePane {
            pane: 1,
            target: 4,
            vertical: false,
            before: false
        }),
        b"move-pane -v -s %1 -t %4\n"
    );
    assert_eq!(
        command(ControlCommand::SwapPane { pane: 1, target: 4 }),
        b"swap-pane -s %1 -t %4\n"
    );
    assert_eq!(command(ControlCommand::Detach), b"detach-client\n");
    let list = command(ControlCommand::ListWindows);
    assert!(list.starts_with(b"list-windows -F "), "{list:?}");
    assert!(list.ends_with(b"\n"));
    // A window name is any text: it is quoted, so it stays one argument.
    assert_eq!(
        command(ControlCommand::RenameWindow {
            window: 1,
            name: "a 'b'; kill-server".to_owned()
        }),
        b"rename-window -t @1 'a '\\''b'\\''; kill-server'\n"
    );
    // A long input becomes several lines, none of them over the limit tmux reads.
    let long = command(ControlCommand::SendKeys {
        pane: 0,
        bytes: vec![b'x'; 5000],
    });
    let lines: Vec<&[u8]> = long
        .split(|b| *b == b'\n')
        .filter(|l| !l.is_empty())
        .collect();
    assert!(lines.len() > 1);
    assert!(lines.iter().all(|line| line.len() < 4096));
    assert_eq!(
        lines
            .iter()
            .map(|l| l.split(|b| *b == b' ').count() - 4)
            .sum::<usize>(),
        5000
    );
}

/// A small deterministic generator, so a failure is reproducible.
struct Rng(u64);

impl Rng {
    fn next(&mut self) -> u64 {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        self.0
    }

    fn below(&mut self, n: usize) -> usize {
        usize::try_from(self.next() % (n as u64)).unwrap()
    }
}

#[test]
fn parser_never_panics() {
    let mut rng = Rng(0x2545_f491_4f6c_dd1d);
    let alphabet: &[u8] = b"%\\0123456789 @$:\n\r\x1bPpbeginendoutputxtd-{},x\xff";
    for _ in 0..10_000 {
        let len = rng.below(200);
        let bytes: Vec<u8> = (0..len)
            .map(|_| {
                if rng.below(4) == 0 {
                    u8::try_from(rng.below(256)).unwrap()
                } else {
                    alphabet[rng.below(alphabet.len())]
                }
            })
            .collect();
        let mut parser = ControlParser::new();
        let _ = parser.feed(&bytes);
        let _ = parser.feed(b"\n");
    }
    // Truncated lines of a valid stream: every prefix of every line.
    for line in STREAM.split(|b| *b == b'\n') {
        for end in 0..=line.len() {
            let mut parser = ControlParser::new();
            let mut bytes = line[..end].to_vec();
            bytes.push(b'\n');
            let _ = parser.feed(&bytes);
        }
    }
    // Any chunking of a valid stream gives the same notifications.
    let whole = parse_all(&[STREAM]);
    for _ in 0..2_000 {
        let mut parser = ControlParser::new();
        let mut got = Vec::new();
        let mut rest = STREAM;
        while !rest.is_empty() {
            let take = 1 + rng.below(rest.len().min(40));
            got.extend(parser.feed(&rest[..take]));
            rest = &rest[take..];
        }
        assert_eq!(got, whole);
    }
}

#[test]
fn buffers_stay_bounded() {
    let mut parser = ControlParser::new();
    // A line with no end never grows the buffer past its limit; the line is dropped.
    let chunk = vec![b'a'; 1 << 20];
    for _ in 0..64 {
        assert_eq!(parser.feed(&chunk), []);
    }
    assert!(parser.buffered() <= dt_mod_tmux::control::MAX_LINE);
    assert_eq!(
        parser.feed(b"\n%window-add @1\n"),
        vec![Notification::WindowAdd(1)]
    );
    // A block that never ends keeps only so many reply lines.
    let mut parser = ControlParser::new();
    let _ = parser.feed(b"%begin 1 1 1\n");
    for _ in 0..100_000 {
        let _ = parser.feed(b"reply line\n");
    }
    let got = parser.feed(b"%end 1 1 1\n");
    assert!(
        matches!(&got[..], [Notification::End { lines, .. }] if lines.len() <= dt_mod_tmux::control::MAX_REPLY_LINES)
    );
}
