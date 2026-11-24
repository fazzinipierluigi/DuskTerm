//! Telnet server for UI tests. Usage: `telnet_server <port> <log file>`.
//! Each connection logs `connect`, gets a `login: ` prompt, and has its input logged and echoed.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use std::io::{Read, Write};
use std::net::TcpListener;
use std::sync::{Arc, Mutex};

fn main() {
    let mut args = std::env::args().skip(1);
    let port: u16 = args.next().expect("port").parse().expect("port");
    let log = Arc::new(Mutex::new(
        std::fs::OpenOptions::new()
            .create(true)
            .append(true)
            .open(args.next().expect("log"))
            .unwrap(),
    ));
    let listener = TcpListener::bind(("127.0.0.1", port)).unwrap();
    for stream in listener.incoming() {
        let Ok(mut stream) = stream else { continue };
        let log = log.clone();
        std::thread::spawn(move || {
            writeln!(log.lock().unwrap(), "connect").unwrap();
            // IAC WILL ECHO, so the client does not echo locally, then the prompt.
            let _ = stream.write_all(&[255, 251, 1]);
            let _ = stream.write_all(b"login: ");
            let mut buffer = [0u8; 4096];
            loop {
                let count = match stream.read(&mut buffer) {
                    Ok(0) | Err(_) => break,
                    Ok(count) => count,
                };
                // Option negotiation from the client is not logged.
                let data: Vec<u8> = strip_commands(&buffer[..count]);
                if data.is_empty() {
                    continue;
                }
                writeln!(
                    log.lock().unwrap(),
                    "data:{}",
                    String::from_utf8_lossy(&data).escape_default()
                )
                .unwrap();
                if stream.write_all(&data).is_err() {
                    break;
                }
            }
        });
    }
}

/// Drops IAC commands: `IAC x` and `IAC x option`, and subnegotiations.
fn strip_commands(bytes: &[u8]) -> Vec<u8> {
    let mut out = Vec::new();
    let mut index = 0;
    while index < bytes.len() {
        if bytes[index] != 255 {
            out.push(bytes[index]);
            index += 1;
            continue;
        }
        match bytes.get(index + 1) {
            Some(250) => {
                // Subnegotiation runs until IAC SE.
                index += 2;
                while index + 1 < bytes.len() && !(bytes[index] == 255 && bytes[index + 1] == 240) {
                    index += 1;
                }
                index += 2;
            }
            Some(251..=254) => index += 3,
            Some(255) => {
                out.push(255);
                index += 2;
            }
            _ => index += 2,
        }
    }
    out
}
