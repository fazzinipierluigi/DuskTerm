//! Providers against a one-shot local server that answers like each API. No network.
#![allow(clippy::unwrap_used, clippy::expect_used)]

use dt_mod_ai::provider::{ChatMessage, InferenceProvider, Role};
use dt_mod_ai::providers::{
    HttpProvider, ProviderConfig, ProviderKind, anthropic_request, gemini_request, openai_request,
};
use dt_mod_ai::tools::ToolCall;
use std::io::{Read, Write};
use std::net::TcpListener;
use std::time::Duration;

/// Serves one request with an event stream and returns the base URL and the raw request.
fn serve(body: String) -> (String, std::thread::JoinHandle<String>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let handle = std::thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let mut request = Vec::new();
        let mut chunk = [0; 8192];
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
        let answer = format!(
            "HTTP/1.1 200 OK\r\ncontent-type: text/event-stream\r\nconnection: close\r\n\r\n{body}"
        );
        stream.write_all(answer.as_bytes()).unwrap();
        String::from_utf8_lossy(&request).into_owned()
    });
    (base, handle)
}

fn config(kind: ProviderKind, base: &str, key: Option<&str>) -> ProviderConfig {
    ProviderConfig {
        kind,
        base_url: base.to_owned(),
        model: "test-model".to_owned(),
        api_key: key.map(str::to_owned),
        max_tokens: 512,
        timeout: Duration::from_secs(10),
    }
}

fn conversation() -> Vec<ChatMessage> {
    vec![
        ChatMessage::new(Role::System, "be careful"),
        ChatMessage::new(Role::User, "why did it fail?"),
    ]
}

fn sse(events: &[&str]) -> String {
    let mut out = String::new();
    for event in events {
        out.push_str("data: ");
        out.push_str(event);
        out.push_str("\n\n");
    }
    out
}

#[test]
fn anthropic_streams_text_and_tool_use() {
    let body = sse(&[
        r#"{"type":"message_start","message":{"usage":{"input_tokens":20,"output_tokens":1}}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"Let me "}}"#,
        r#"{"type":"content_block_delta","index":0,"delta":{"type":"text_delta","text":"look."}}"#,
        r#"{"type":"content_block_start","index":1,"content_block":{"type":"tool_use","id":"toolu_1","name":"read_last_command_output","input":{}}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"{\"pa"}}"#,
        r#"{"type":"content_block_delta","index":1,"delta":{"type":"input_json_delta","partial_json":"ne\":\"1\"}"}}"#,
        r#"{"type":"message_delta","usage":{"output_tokens":15}}"#,
    ]);
    let (base, server) = serve(body);
    let mut provider = HttpProvider::new(config(ProviderKind::Anthropic, &base, Some("sk-test")));
    let mut streamed = String::new();
    let reply = provider
        .complete(&conversation(), &mut |text| streamed.push_str(text))
        .unwrap();
    assert_eq!(streamed, "Let me look.");
    assert_eq!(reply.text, "Let me look.");
    assert_eq!(
        reply.tool_calls,
        [ToolCall::ReadLastCommandOutput { pane: "1".into() }]
    );
    assert_eq!(reply.call_ids, ["toolu_1"]);
    assert_eq!(reply.tokens, 36);
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /v1/messages "));
    assert!(request.to_lowercase().contains("x-api-key: sk-test"));
    assert!(request.contains("\"system\":\"be careful\""));
}

#[test]
fn openai_compatible_streams_fragmented_tool_calls() {
    let body = sse(&[
        r#"{"choices":[{"delta":{"content":"Running "}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"id":"call_9","function":{"name":"run_command","arguments":"{\"pane\":\"1\","}}]}}]}"#,
        r#"{"choices":[{"delta":{"tool_calls":[{"index":0,"function":{"arguments":"\"command\":\"ls\"}"}}]}}]}"#,
        r#"{"choices":[],"usage":{"total_tokens":42}}"#,
        "[DONE]",
    ]);
    let (base, server) = serve(body);
    // A local server such as Ollama: a base URL with /v1 and no key.
    let mut provider = HttpProvider::new(config(ProviderKind::OpenAi, &format!("{base}/v1"), None));
    let reply = provider.complete(&conversation(), &mut |_| {}).unwrap();
    assert_eq!(reply.text, "Running ");
    assert_eq!(
        reply.tool_calls,
        [ToolCall::RunCommand {
            pane: "1".into(),
            command: "ls".into(),
            timeout_secs: 60
        }]
    );
    assert_eq!(reply.call_ids, ["call_9"]);
    assert_eq!(reply.tokens, 42);
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /v1/chat/completions "));
    assert!(!request.to_lowercase().contains("authorization"));
}

#[test]
fn gemini_streams_function_calls() {
    let body = sse(&[
        r#"{"candidates":[{"content":{"parts":[{"text":"Checking."}]}}]}"#,
        r#"{"candidates":[{"content":{"parts":[{"functionCall":{"name":"list_panes","args":{}}}]}}],"usageMetadata":{"totalTokenCount":7}}"#,
    ]);
    let (base, server) = serve(body);
    let mut provider = HttpProvider::new(config(ProviderKind::Gemini, &base, Some("g-key")));
    let reply = provider.complete(&conversation(), &mut |_| {}).unwrap();
    assert_eq!(reply.text, "Checking.");
    assert_eq!(reply.tool_calls, [ToolCall::ListPanes]);
    assert_eq!(reply.tokens, 7);
    let request = server.join().unwrap();
    assert!(request.starts_with("POST /v1beta/models/test-model:streamGenerateContent?alt=sse "));
    assert!(request.to_lowercase().contains("x-goog-api-key: g-key"));
}

#[test]
fn provider_errors_reach_the_user() {
    let body =
        sse(&[r#"{"type":"error","error":{"type":"overloaded_error","message":"Overloaded"}}"#]);
    let (base, _server) = serve(body);
    let mut provider = HttpProvider::new(config(ProviderKind::Anthropic, &base, Some("k")));
    assert_eq!(
        provider.complete(&conversation(), &mut |_| {}),
        Err("Overloaded".to_owned())
    );
}

fn with_tool_round() -> Vec<ChatMessage> {
    let mut messages = conversation();
    messages.push(ChatMessage {
        role: Role::Assistant,
        text: "Reading.".to_owned(),
        calls: vec![("id_1".to_owned(), ToolCall::ReadScreen { pane: "1".into() })],
        call_id: None,
    });
    messages.push(ChatMessage {
        role: Role::Tool,
        text: "$ make\nerror".to_owned(),
        calls: Vec::new(),
        call_id: Some("id_1".to_owned()),
    });
    messages.push(ChatMessage::new(Role::User, "and now?"));
    messages
}

#[test]
fn requests_pair_tool_results_with_their_calls() {
    let config = config(ProviderKind::Anthropic, "", None);
    let anthropic = anthropic_request(&config, &with_tool_round());
    let turns = anthropic["messages"].as_array().unwrap();
    // The tool result and the next question share one user turn, as Anthropic requires.
    assert_eq!(turns.len(), 3);
    assert_eq!(turns[1]["content"][1]["type"], "tool_use");
    assert_eq!(turns[2]["content"][0]["tool_use_id"], "id_1");
    assert_eq!(turns[2]["content"][1]["text"], "and now?");

    let openai = openai_request(&config, &with_tool_round());
    let messages = openai["messages"].as_array().unwrap();
    assert_eq!(
        messages[2]["tool_calls"][0]["function"]["arguments"],
        "{\"pane\":\"1\"}"
    );
    assert_eq!(messages[3]["tool_call_id"], "id_1");

    let gemini = gemini_request(&with_tool_round());
    let contents = gemini["contents"].as_array().unwrap();
    assert_eq!(
        contents[1]["parts"][1]["functionCall"]["name"],
        "read_screen"
    );
    assert_eq!(
        contents[2]["parts"][0]["functionResponse"]["name"],
        "read_screen"
    );
}
