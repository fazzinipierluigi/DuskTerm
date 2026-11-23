//! Keyboard and mouse encoding.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_core::input::{InputModes, Key, KeyInput, Mods, encode_key};
use dt_core::mouse::{MouseAction, MouseButton, MouseInput, MouseLevel, MouseModes, encode_mouse};

const NONE: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: false,
};
const CTRL: Mods = Mods {
    ctrl: true,
    alt: false,
    shift: false,
};
const ALT: Mods = Mods {
    ctrl: false,
    alt: true,
    shift: false,
};
const SHIFT: Mods = Mods {
    ctrl: false,
    alt: false,
    shift: true,
};

fn key(key: Key, mods: Mods) -> Vec<u8> {
    encode_key(&KeyInput { key, mods }, &InputModes::default()).unwrap()
}

#[test]
fn arrows_follow_application_cursor_mode() {
    assert_eq!(key(Key::Up, NONE), b"\x1b[A");
    let app = InputModes {
        application_cursor: true,
        ..InputModes::default()
    };
    assert_eq!(
        encode_key(
            &KeyInput {
                key: Key::Up,
                mods: NONE
            },
            &app
        )
        .unwrap(),
        b"\x1bOA"
    );
    assert_eq!(key(Key::Left, CTRL), b"\x1b[1;5D");
    assert_eq!(key(Key::Home, NONE), b"\x1b[H");
    assert_eq!(key(Key::End, SHIFT), b"\x1b[1;2F");
}

#[test]
fn ctrl_and_alt_encoding() {
    assert_eq!(key(Key::Char('c'), CTRL), [3]);
    assert_eq!(key(Key::Char('C'), CTRL), [3]);
    assert_eq!(key(Key::Char(' '), CTRL), [0]);
    assert_eq!(key(Key::Char('['), CTRL), [0x1b]);
    assert_eq!(key(Key::Char('?'), CTRL), [0x7f]);
    assert_eq!(key(Key::Char('x'), ALT), b"\x1bx");
    assert_eq!(key(Key::Char('é'), NONE), "é".as_bytes());
    assert_eq!(key(Key::Backspace, NONE), [0x7f]);
    assert_eq!(key(Key::Backspace, CTRL), [0x08]);
    assert_eq!(key(Key::Tab, SHIFT), b"\x1b[Z");
    assert_eq!(key(Key::Enter, NONE), b"\r");
    assert_eq!(key(Key::Enter, ALT), b"\x1b\r");
}

#[test]
fn function_keys() {
    assert_eq!(key(Key::F(1), NONE), b"\x1bOP");
    assert_eq!(key(Key::F(4), NONE), b"\x1bOS");
    assert_eq!(key(Key::F(2), SHIFT), b"\x1b[1;2Q");
    assert_eq!(key(Key::F(5), NONE), b"\x1b[15~");
    assert_eq!(key(Key::F(12), CTRL), b"\x1b[24;5~");
    assert_eq!(key(Key::Delete, NONE), b"\x1b[3~");
    assert_eq!(key(Key::PageUp, NONE), b"\x1b[5~");
    assert!(
        encode_key(
            &KeyInput {
                key: Key::F(40),
                mods: NONE
            },
            &InputModes::default()
        )
        .is_none()
    );
}

#[test]
fn mouse_sgr_and_legacy() {
    let press = MouseInput {
        button: MouseButton::Left,
        action: MouseAction::Press,
        col: 4,
        row: 9,
        mods: NONE,
    };
    let release = MouseInput {
        action: MouseAction::Release,
        ..press
    };
    let motion = MouseInput {
        action: MouseAction::Motion,
        ..press
    };
    let sgr = MouseModes {
        level: MouseLevel::Press,
        sgr: true,
    };
    assert_eq!(encode_mouse(&press, &sgr).unwrap(), b"\x1b[<0;5;10M");
    assert_eq!(encode_mouse(&release, &sgr).unwrap(), b"\x1b[<0;5;10m");
    assert!(encode_mouse(&motion, &sgr).is_none());
    let drag = MouseModes {
        level: MouseLevel::Drag,
        sgr: true,
    };
    assert_eq!(encode_mouse(&motion, &drag).unwrap(), b"\x1b[<32;5;10M");
    let legacy = MouseModes {
        level: MouseLevel::Press,
        sgr: false,
    };
    assert_eq!(
        encode_mouse(&press, &legacy).unwrap(),
        [0x1b, b'[', b'M', 32, 37, 42]
    );
    assert_eq!(
        encode_mouse(&release, &legacy).unwrap(),
        [0x1b, b'[', b'M', 35, 37, 42]
    );
    let far = MouseInput { col: 500, ..press };
    assert!(encode_mouse(&far, &legacy).is_none());
    assert!(
        encode_mouse(
            &press,
            &MouseModes {
                level: MouseLevel::Off,
                sgr: true
            }
        )
        .is_none()
    );
    let wheel = MouseInput {
        button: MouseButton::WheelUp,
        ..press
    };
    assert_eq!(encode_mouse(&wheel, &sgr).unwrap(), b"\x1b[<64;5;10M");
}
