//! The client against a one-shot local server; no network.
#![allow(clippy::unwrap_used)]

use dt_http::{Client, HttpError};
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// Serves one request with `answer` and returns the request text.
fn serve(answer: &'static str) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 4096];
        // Headers, then as many body bytes as content-length announces.
        loop {
            let read = stream.read(&mut chunk).unwrap();
            request.extend_from_slice(&chunk[..read]);
            let text = String::from_utf8_lossy(&request).to_lowercase();
            if let Some(end) = text.find("\r\n\r\n") {
                let length = text
                    .lines()
                    .find_map(|line| line.strip_prefix("content-length: "))
                    .and_then(|value| value.trim().parse::<usize>().ok())
                    .unwrap_or(0);
                if request.len() >= end + 4 + length {
                    break;
                }
            }
            if read == 0 {
                break;
            }
        }
        stream.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (url, handle)
}

#[test]
fn get_reads_body_and_sends_product_user_agent() {
    let (url, server) =
        serve("HTTP/1.1 200 OK\r\ncontent-length: 5\r\nconnection: close\r\n\r\nhello");
    let mut seen = 0;
    let body = Client::new().get(&url, &[("accept", "text/plain")], 100, |read, total| {
        seen = read;
        assert_eq!(total, Some(5));
    });
    assert_eq!(body.unwrap(), b"hello");
    assert_eq!(seen, 5);
    let request = server.join().unwrap().to_lowercase();
    assert!(request.contains("user-agent: duskterm/"), "{request}");
    assert!(request.contains("accept: text/plain"));
}

#[test]
fn error_status_keeps_the_body() {
    let (url, _server) =
        serve("HTTP/1.1 401 Unauthorized\r\ncontent-length: 7\r\nconnection: close\r\n\r\nno key!");
    match Client::new().get_text(&url, &[], 100) {
        Err(HttpError::Status { status, body }) => {
            assert_eq!(status, 401);
            assert_eq!(body, "no key!");
        }
        other => panic!("{other:?}"),
    }
}

#[test]
fn announced_length_over_limit_is_refused() {
    let (url, _server) =
        serve("HTTP/1.1 200 OK\r\ncontent-length: 500\r\nconnection: close\r\n\r\n");
    assert!(matches!(
        Client::new().get(&url, &[], 10, |_, _| {}),
        Err(HttpError::TooLarge(10))
    ));
}

#[test]
fn post_streams_lines() {
    let (url, server) = serve(
        "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\ndata: one\r\n\r\ndata: two\n",
    );
    let lines: Vec<String> = Client::new()
        .post_json_lines(&url, &[("x-api-key", "k")], "{}", Duration::from_secs(5))
        .unwrap()
        .map(Result::unwrap)
        .collect();
    assert_eq!(lines, ["data: one", "", "data: two"]);
    let request = server.join().unwrap();
    assert!(request.starts_with("POST / HTTP/1.1"));
    assert!(request.ends_with("{}"), "{request}");
}
