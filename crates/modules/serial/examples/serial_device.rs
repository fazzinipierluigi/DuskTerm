//! A fake serial device for UI tests: a pseudo-terminal whose port path is written to a file.
//! Usage: `serial_device <path file> <log file>`. It prints `login: `, then logs what it reads.
#![allow(clippy::unwrap_used, clippy::expect_used)]

// A pseudo-terminal path (`tty_name`) exists on Unix only; elsewhere the example is an empty stub.
#[cfg(unix)]
use portable_pty::{PtySize, native_pty_system};
#[cfg(unix)]
use std::io::{Read, Write};

#[cfg(not(unix))]
fn main() {
    eprintln!("serial_device needs a Unix pseudo-terminal");
}

#[cfg(unix)]
fn main() {
    let mut args = std::env::args().skip(1);
    let path_file = args.next().expect("path file");
    let mut log = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(args.next().expect("log"))
        .unwrap();
    let pair = native_pty_system().openpty(PtySize::default()).unwrap();
    let path = pair.master.tty_name().unwrap();
    let mut writer = pair.master.take_writer().unwrap();
    let mut reader = pair.master.try_clone_reader().unwrap();
    writer.write_all(b"login: ").unwrap();
    writer.flush().unwrap();
    std::fs::write(&path_file, path.display().to_string()).unwrap();
    writeln!(log, "ready").unwrap();
    let mut buffer = [0u8; 1024];
    loop {
        let count = match reader.read(&mut buffer) {
            Ok(0) | Err(_) => break,
            Ok(count) => count,
        };
        writeln!(
            log,
            "data:{}",
            String::from_utf8_lossy(&buffer[..count]).escape_default()
        )
        .unwrap();
    }
}
