//! Drives a real `sz` or `rz` through pipes, to check interoperability with lrzsz.
//!
//! `zm_peer recv <dir> <command...>` receives what the command sends.
//! `zm_peer send <file> <command...>` sends one file to the command.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_zmodem::{Event, OutgoingFile, Receiver, Sender, safe_file_name};
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let (mode, target, command) = (&args[0], PathBuf::from(&args[1]), &args[2..]);
    let mut child = Command::new(&command[0])
        .args(&command[1..])
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .expect("spawn");
    let mut stdin = child.stdin.take().unwrap();
    let mut stdout = child.stdout.take().unwrap();
    let (tx, rx) = mpsc::channel::<Vec<u8>>();
    std::thread::spawn(move || {
        let mut buffer = [0; 16384];
        while let Ok(read) = stdout.read(&mut buffer) {
            if read == 0 || tx.send(buffer[..read].to_vec()).is_err() {
                break;
            }
        }
    });
    let outcome = if mode == "recv" {
        receive(&target, &rx, &mut stdin)
    } else {
        send(&target, &rx, &mut stdin)
    };
    drop(stdin);
    let status = child.wait().expect("wait");
    println!("outcome {outcome:?} peer {status}");
}

fn next(rx: &mpsc::Receiver<Vec<u8>>) -> Option<Vec<u8>> {
    rx.recv_timeout(Duration::from_secs(10)).ok()
}

fn receive(dir: &std::path::Path, rx: &mpsc::Receiver<Vec<u8>>, peer: &mut impl Write) -> Event {
    let mut receiver = Receiver::new();
    let mut file = None;
    let mut started = false;
    loop {
        let bytes = next(rx).expect("peer went silent");
        if started {
            receiver.feed(&bytes);
        } else {
            // Text before the first header, such as `rz` banners, is terminal output.
            let Some(at) = dt_mod_zmodem::detect_start(&bytes) else {
                continue;
            };
            started = true;
            receiver.feed(&bytes[at..]);
        }
        while let Some(event) = receiver.next_event() {
            match event {
                Event::Offer { name, size } => {
                    let name = safe_file_name(&name).expect("unsafe name");
                    println!("offer {name} {size:?}");
                    file = Some(std::fs::File::create(dir.join(name)).unwrap());
                    receiver.accept(0);
                }
                Event::Data(data) => file.as_mut().unwrap().write_all(&data).unwrap(),
                Event::FileDone => file = None,
                done @ (Event::Finished | Event::Cancelled) => {
                    peer.write_all(&receiver.take_output()).unwrap();
                    return done;
                }
                _ => {}
            }
        }
        peer.write_all(&receiver.take_output()).unwrap();
    }
}

fn send(path: &std::path::Path, rx: &mpsc::Receiver<Vec<u8>>, peer: &mut impl Write) -> Event {
    let mut source = std::fs::File::open(path).unwrap();
    let size = source.metadata().unwrap().len();
    let name = path.file_name().unwrap().to_string_lossy().into_owned();
    let mut sender = Sender::new(vec![OutgoingFile {
        name,
        size,
        modified: 0,
    }]);
    let mut buffer = vec![0; dt_mod_zmodem::CHUNK];
    loop {
        if sender.wants_data().is_none() {
            let bytes = next(rx).expect("peer went silent");
            sender.feed(&bytes);
        }
        while let Ok(bytes) = rx.try_recv() {
            sender.feed(&bytes);
        }
        while let Some(event) = sender.next_event() {
            match event {
                Event::Seek { offset, .. } => {
                    source.seek(SeekFrom::Start(offset)).unwrap();
                }
                done @ (Event::Finished | Event::Cancelled) => {
                    peer.write_all(&sender.take_output()).unwrap();
                    return done;
                }
                _ => {}
            }
        }
        if let Some(want) = sender.wants_data() {
            let read = source.read(&mut buffer[..want]).unwrap();
            let at = source.stream_position().unwrap();
            sender.push_data(&buffer[..read], at >= size);
        }
        peer.write_all(&sender.take_output()).unwrap();
    }
}
