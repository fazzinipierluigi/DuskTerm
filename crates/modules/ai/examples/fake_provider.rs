//! A scripted OpenAI-compatible server for real-key flows: lists panes, reads the last error,
//! proposes a fix, then confirms. It never calls a real model.
//! Usage: `fake_provider PORT FIX_COMMAND`.

use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};

fn read_request(stream: &mut TcpStream) -> Option<String> {
    let mut request = Vec::new();
    let mut chunk = [0; 16384];
    loop {
        let read = stream.read(&mut chunk).ok()?;
        if read == 0 {
            return None;
        }
        request.extend_from_slice(&chunk[..read]);
        let text = String::from_utf8_lossy(&request).into_owned();
        let lower = text.to_lowercase();
        if let Some(end) = lower.find("\r\n\r\n") {
            let length = lower
                .lines()
                .find_map(|line| line.strip_prefix("content-length: "))
                .and_then(|value| value.trim().parse::<usize>().ok())
                .unwrap_or(0);
            if request.len() >= end + 4 + length {
                return Some(text[end + 4..].to_owned());
            }
        }
    }
}

fn chunk(delta: &Value) -> String {
    format!("data: {}\n\n", json!({"choices": [{"delta": delta}]}))
}

fn tool(name: &str, arguments: &Value) -> String {
    chunk(
        &json!({"tool_calls": [{"index": 0, "id": format!("call_{name}"), "function": {"name": name, "arguments": arguments.to_string()}}]}),
    )
}

fn reply(body: &Value, fix: &str) -> String {
    let messages = body["messages"].as_array().cloned().unwrap_or_default();
    let results: Vec<&Value> = messages.iter().filter(|m| m["role"] == "tool").collect();
    let pane = results
        .first()
        .and_then(|first| first["content"].as_str())
        // Tool output arrives inside untrusted-output tags: take the JSON array within.
        .and_then(|text| text.get(text.find('[')?..=text.rfind(']')?))
        .and_then(|text| serde_json::from_str::<Value>(text).ok())
        .and_then(|panes| panes[0]["id"].as_str().map(str::to_owned))
        .unwrap_or_default();
    let events = match results.len() {
        0 => {
            chunk(&json!({"content": "Let me look at your panes. "}))
                + &tool("list_panes", &json!({}))
        }
        1 => tool("read_last_command_output", &json!({"pane": pane})),
        2 => {
            chunk(&json!({"content": "The path does not exist; I will create it. "}))
                + &tool(
                    "run_command",
                    &json!({"pane": pane, "command": fix, "timeout_secs": 20}),
                )
        }
        _ => chunk(&json!({"content": "Fixed and verified."})),
    };
    format!("{events}data: [DONE]\n\n")
}

fn main() {
    let mut args = std::env::args().skip(1);
    let port = args.next().unwrap_or_else(|| "8099".to_owned());
    let fix = args.next().unwrap_or_else(|| "true".to_owned());
    let Ok(listener) = TcpListener::bind(format!("127.0.0.1:{port}")) else {
        eprintln!("cannot listen on {port}");
        return;
    };
    for stream in listener.incoming().flatten() {
        let mut stream = stream;
        let Some(body) = read_request(&mut stream) else {
            continue;
        };
        let body: Value = serde_json::from_str(&body).unwrap_or(Value::Null);
        let events = reply(&body, &fix);
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{events}"
        );
        let _ = stream.write_all(answer.as_bytes());
    }
}
