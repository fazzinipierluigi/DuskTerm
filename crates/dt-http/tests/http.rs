//! The client against a one-shot local server; no network.
#![allow(clippy::unwrap_used)]

use dt_http::{Answer, Client, HttpError, loopback_http};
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

#[test]
fn post_bytes_sends_binary_and_reads_up_to_the_limit() {
    let (url, server) =
        serve("HTTP/1.1 200 OK\r\ncontent-length: 4\r\nconnection: close\r\n\r\n\0\x01\x02\x03");
    let body = Client::new()
        .post_bytes(&url, &[("git-protocol", "version=2")], b"\0bin\xff", 100)
        .unwrap();
    assert_eq!(body, b"\0\x01\x02\x03");
    let request = server.join().unwrap().to_lowercase();
    assert!(request.contains("git-protocol: version=2"), "{request}");
    assert!(request.contains("content-length: 5"), "{request}");

    // Without a length, a body over the limit is still refused.
    let (url, _server) = serve("HTTP/1.1 200 OK\r\nconnection: close\r\n\r\n0123456789abcdef");
    assert!(matches!(
        Client::new().post_bytes(&url, &[], b"", 10),
        Err(HttpError::TooLarge(10))
    ));
}

#[test]
fn post_bytes_does_not_follow_redirects() {
    let (url, _server) = serve(
        "HTTP/1.1 307 Temporary Redirect\r\nlocation: http://127.0.0.1:9/\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    );
    assert!(matches!(
        Client::new().post_bytes(&url, &[], b"x", 100),
        Err(HttpError::Status { status: 307, .. })
    ));
}

#[test]
fn get_once_returns_the_redirect_target() {
    let (url, _server) = serve(
        "HTTP/1.1 301 Moved Permanently\r\nlocation: https://example.invalid/x\r\ncontent-length: 0\r\nconnection: close\r\n\r\n",
    );
    match Client::new().get_once(&url, &[], 100).unwrap() {
        Answer::Redirect(location) => assert_eq!(location, "https://example.invalid/x"),
        Answer::Body(body) => panic!("{body:?}"),
    }
    let (url, _server) =
        serve("HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
    assert!(matches!(
        Client::new().get_once(&url, &[], 100).unwrap(),
        Answer::Body(body) if body == b"ok"
    ));
}

#[test]
fn loopback_http_accepts_only_a_loopback_host() {
    for url in [
        "http://127.0.0.1",
        "http://localhost:8080/x",
        "http://[::1]/a",
    ] {
        assert!(loopback_http(url), "{url}");
    }
    for url in [
        "https://127.0.0.1/",
        "http://127.0.0.1.evil/",
        "http://127.0.0.1@evil/",
        "http://localhost:/x",
        "http://localhost:80x/",
        "http://example.com/",
    ] {
        assert!(!loopback_http(url), "{url}");
    }
}

#[test]
fn cancel_stops_an_answer_between_reads() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/", listener.local_addr().unwrap());
    let cancel = Arc::new(AtomicBool::new(false));
    let (sent, wait) = std::sync::mpsc::channel::<()>();
    let flag = cancel.clone();
    let server = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = [0; 4096];
        let _ = stream.read(&mut request).unwrap();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 1000000\r\n\r\n")
            .unwrap();
        stream.write_all(&[b'x'; 1000]).unwrap();
        stream.flush().unwrap();
        // The client has the first bytes; the user cancels, then more data arrives.
        std::thread::sleep(Duration::from_millis(200));
        flag.store(true, Ordering::Relaxed);
        let _ = stream.write_all(&[b'x'; 1000]);
        let _ = wait.recv_timeout(Duration::from_secs(10));
    });
    let client = Client::new().with_cancel(cancel.clone());
    assert!(!client.cancelled());
    let result = client.post_bytes(&url, &[], b"x", 10_000_000);
    assert!(matches!(result, Err(HttpError::Cancelled)), "{result:?}");
    assert!(client.cancelled());
    // A cancelled client sends nothing more.
    assert!(matches!(
        client.get_once(&url, &[], 10),
        Err(HttpError::Cancelled)
    ));
    sent.send(()).unwrap();
    server.join().unwrap();
}
