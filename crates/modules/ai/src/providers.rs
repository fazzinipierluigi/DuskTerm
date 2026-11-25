//! HTTP providers: Anthropic Messages, OpenAI Chat Completions (and every compatible server:
//! Ollama, LM Studio, OpenRouter, vLLM) and Google Gemini, with streaming and tool calls.
//! Each request is built from the already redacted conversation; keys travel only in headers.

#![allow(
    clippy::doc_markdown,
    reason = "product names such as OpenAI and OpenRouter"
)]

use crate::provider::{ChatMessage, InferenceProvider, ProviderReply, Role};
use crate::tools::{ToolCall, tool_specs};
use serde_json::{Value, json};
use std::time::Duration;

/// Which API a provider speaks.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ProviderKind {
    Anthropic,
    /// OpenAI and every server with an OpenAI-compatible `/chat/completions`.
    OpenAi,
    Gemini,
}

impl ProviderKind {
    /// The public endpoint used when no base URL is set.
    #[must_use]
    pub const fn default_base_url(self) -> &'static str {
        match self {
            Self::Anthropic => "https://api.anthropic.com",
            Self::OpenAi => "https://api.openai.com/v1",
            Self::Gemini => "https://generativelanguage.googleapis.com",
        }
    }
}

/// Where and how to reach a model.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderConfig {
    pub kind: ProviderKind,
    /// Without a trailing slash. Empty uses `kind.default_base_url()`.
    pub base_url: String,
    pub model: String,
    /// `None` for local servers that need no key.
    pub api_key: Option<String>,
    pub max_tokens: u32,
    pub timeout: Duration,
}

/// A provider over HTTPS.
pub struct HttpProvider {
    config: ProviderConfig,
    client: dt_http::Client,
}

impl HttpProvider {
    #[must_use]
    pub fn new(config: ProviderConfig) -> Self {
        Self {
            config,
            client: dt_http::Client::new(),
        }
    }

    fn base(&self) -> &str {
        let base = self.config.base_url.trim_end_matches('/');
        if base.is_empty() {
            self.config.kind.default_base_url()
        } else {
            base
        }
    }
}

fn system_text(messages: &[ChatMessage]) -> String {
    messages
        .iter()
        .filter(|message| message.role == Role::System)
        .map(|message| message.text.as_str())
        .collect::<Vec<_>>()
        .join("\n\n")
}

/// The JSON body of an Anthropic Messages request.
#[must_use]
pub fn anthropic_request(config: &ProviderConfig, messages: &[ChatMessage]) -> Value {
    let mut out: Vec<Value> = Vec::new();
    for message in messages {
        let (role, content) = match message.role {
            Role::System => continue,
            Role::User => ("user", json!([{"type": "text", "text": message.text}])),
            Role::Assistant => {
                let mut blocks = Vec::new();
                if !message.text.is_empty() {
                    blocks.push(json!({"type": "text", "text": message.text}));
                }
                for (id, call) in &message.calls {
                    blocks.push(json!({"type": "tool_use", "id": id, "name": call.name(), "input": call.arguments()}));
                }
                if blocks.is_empty() {
                    continue;
                }
                ("assistant", Value::Array(blocks))
            }
            Role::Tool => (
                "user",
                json!([{"type": "tool_result", "tool_use_id": message.call_id, "content": message.text}]),
            ),
        };
        // Anthropic wants alternating roles: consecutive user blocks are merged.
        if let Some(last) = out.last_mut()
            && last["role"] == role
            && let (Some(blocks), Some(more)) = (last["content"].as_array_mut(), content.as_array())
        {
            blocks.extend(more.iter().cloned());
            continue;
        }
        out.push(json!({"role": role, "content": content}));
    }
    let tools: Vec<Value> = tool_specs()
        .into_iter()
        .map(|spec| json!({"name": spec.name, "description": spec.description, "input_schema": spec.parameters}))
        .collect();
    json!({
        "model": config.model,
        "max_tokens": config.max_tokens,
        "system": system_text(messages),
        "messages": out,
        "tools": tools,
        "stream": true,
    })
}

/// The JSON body of an OpenAI Chat Completions request.
#[must_use]
pub fn openai_request(config: &ProviderConfig, messages: &[ChatMessage]) -> Value {
    let out: Vec<Value> = messages
        .iter()
        .map(|message| match message.role {
            Role::System => json!({"role": "system", "content": message.text}),
            Role::User => json!({"role": "user", "content": message.text}),
            Role::Assistant => {
                let mut value = json!({"role": "assistant", "content": message.text});
                if !message.calls.is_empty() {
                    value["tool_calls"] = message
                        .calls
                        .iter()
                        .map(|(id, call)| json!({"id": id, "type": "function", "function": {"name": call.name(), "arguments": call.arguments().to_string()}}))
                        .collect();
                }
                value
            }
            Role::Tool => {
                json!({"role": "tool", "tool_call_id": message.call_id, "content": message.text})
            }
        })
        .collect();
    let tools: Vec<Value> = tool_specs()
        .into_iter()
        .map(|spec| json!({"type": "function", "function": {"name": spec.name, "description": spec.description, "parameters": spec.parameters}}))
        .collect();
    json!({
        "model": config.model,
        "max_tokens": config.max_tokens,
        "messages": out,
        "tools": tools,
        "stream": true,
        "stream_options": {"include_usage": true},
    })
}

/// The JSON body of a Gemini `streamGenerateContent` request. Gemini pairs results with calls
/// by tool name, so the name is looked up from the call's id.
#[must_use]
pub fn gemini_request(messages: &[ChatMessage]) -> Value {
    let name_of = |id: &str| {
        messages
            .iter()
            .flat_map(|message| &message.calls)
            .find(|(call_id, _)| call_id == id)
            .map_or("unknown", |(_, call)| call.name())
    };
    let mut contents: Vec<Value> = Vec::new();
    for message in messages {
        let (role, parts) = match message.role {
            Role::System => continue,
            Role::User => ("user", vec![json!({"text": message.text})]),
            Role::Assistant => {
                let mut parts = Vec::new();
                if !message.text.is_empty() {
                    parts.push(json!({"text": message.text}));
                }
                for (_, call) in &message.calls {
                    parts.push(
                        json!({"functionCall": {"name": call.name(), "args": call.arguments()}}),
                    );
                }
                if parts.is_empty() {
                    continue;
                }
                ("model", parts)
            }
            Role::Tool => (
                "user",
                vec![json!({"functionResponse": {
                    "name": name_of(message.call_id.as_deref().unwrap_or_default()),
                    "response": {"content": message.text},
                }})],
            ),
        };
        if let Some(last) = contents.last_mut()
            && last["role"] == role
            && let Some(existing) = last["parts"].as_array_mut()
        {
            existing.extend(parts);
            continue;
        }
        contents.push(json!({"role": role, "parts": parts}));
    }
    let declarations: Vec<Value> = tool_specs()
        .into_iter()
        .map(|spec| json!({"name": spec.name, "description": spec.description, "parameters": spec.parameters}))
        .collect();
    json!({
        "systemInstruction": {"parts": [{"text": system_text(messages)}]},
        "contents": contents,
        "tools": [{"functionDeclarations": declarations}],
    })
}

/// A tool call being streamed: its id, name and argument text so far.
#[derive(Default)]
struct PendingCall {
    id: String,
    name: String,
    arguments: String,
}

/// Collects a streamed reply.
#[derive(Default)]
struct Collector {
    text: String,
    calls: Vec<PendingCall>,
    tokens: u64,
    error: Option<String>,
}

impl Collector {
    fn finish(self) -> Result<ProviderReply, String> {
        if let Some(error) = self.error {
            return Err(error);
        }
        let mut reply = ProviderReply {
            text: self.text,
            tokens: self.tokens,
            ..ProviderReply::default()
        };
        for call in self.calls {
            let arguments = if call.arguments.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(&call.arguments)
                    .map_err(|error| format!("{}: invalid arguments: {error}", call.name))?
            };
            reply
                .tool_calls
                .push(ToolCall::from_parts(&call.name, &arguments)?);
            reply.call_ids.push(call.id);
        }
        Ok(reply)
    }
}

fn provider_error(event: &Value) -> Option<String> {
    let error = event.get("error")?;
    Some(
        error
            .get("message")
            .and_then(Value::as_str)
            .map_or_else(|| error.to_string(), str::to_owned),
    )
}

/// Reads one Anthropic stream event.
fn anthropic_event(event: &Value, collected: &mut Collector, on_text: &mut dyn FnMut(&str)) {
    if let Some(message) = provider_error(event) {
        collected.error = Some(message);
        return;
    }
    let usage = |value: &Value, key: &str| value.get(key).and_then(Value::as_u64).unwrap_or(0);
    match event["type"].as_str().unwrap_or_default() {
        "message_start" => {
            let usage_value = &event["message"]["usage"];
            collected.tokens +=
                usage(usage_value, "input_tokens") + usage(usage_value, "output_tokens");
        }
        "content_block_start" if event["content_block"]["type"] == "tool_use" => {
            collected.calls.push(PendingCall {
                id: event["content_block"]["id"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                name: event["content_block"]["name"]
                    .as_str()
                    .unwrap_or_default()
                    .to_owned(),
                arguments: String::new(),
            });
        }
        "content_block_delta" => match event["delta"]["type"].as_str() {
            Some("text_delta") => {
                let text = event["delta"]["text"].as_str().unwrap_or_default();
                collected.text.push_str(text);
                on_text(text);
            }
            Some("input_json_delta") => {
                if let Some(call) = collected.calls.last_mut() {
                    call.arguments
                        .push_str(event["delta"]["partial_json"].as_str().unwrap_or_default());
                }
            }
            _ => {}
        },
        "message_delta" => collected.tokens += usage(&event["usage"], "output_tokens"),
        _ => {}
    }
}

/// Reads one OpenAI stream chunk.
fn openai_event(event: &Value, collected: &mut Collector, on_text: &mut dyn FnMut(&str)) {
    if let Some(message) = provider_error(event) {
        collected.error = Some(message);
        return;
    }
    if let Some(total) = event["usage"]["total_tokens"].as_u64() {
        collected.tokens = total;
    }
    let delta = &event["choices"][0]["delta"];
    if let Some(text) = delta["content"].as_str() {
        collected.text.push_str(text);
        on_text(text);
    }
    for part in delta["tool_calls"].as_array().into_iter().flatten() {
        let index = part["index"]
            .as_u64()
            .and_then(|index| usize::try_from(index).ok())
            .unwrap_or(collected.calls.len());
        while collected.calls.len() <= index {
            collected.calls.push(PendingCall::default());
        }
        let call = &mut collected.calls[index];
        if let Some(id) = part["id"].as_str() {
            id.clone_into(&mut call.id);
        }
        if let Some(name) = part["function"]["name"].as_str() {
            call.name.push_str(name);
        }
        if let Some(arguments) = part["function"]["arguments"].as_str() {
            call.arguments.push_str(arguments);
        }
    }
}

/// Reads one Gemini stream chunk. Gemini sends whole function calls.
fn gemini_event(event: &Value, collected: &mut Collector, on_text: &mut dyn FnMut(&str)) {
    if let Some(message) = provider_error(event) {
        collected.error = Some(message);
        return;
    }
    if let Some(total) = event["usageMetadata"]["totalTokenCount"].as_u64() {
        collected.tokens = total;
    }
    for part in event["candidates"][0]["content"]["parts"]
        .as_array()
        .into_iter()
        .flatten()
    {
        if let Some(text) = part["text"].as_str() {
            collected.text.push_str(text);
            on_text(text);
        }
        if let Some(call) = part.get("functionCall") {
            collected.calls.push(PendingCall {
                id: call["id"].as_str().unwrap_or_default().to_owned(),
                name: call["name"].as_str().unwrap_or_default().to_owned(),
                arguments: call["args"].to_string(),
            });
        }
    }
}

/// Feeds server-sent events to `handle`, one JSON `data:` payload at a time.
///
/// # Errors
/// A network failure while streaming.
pub fn read_events(
    lines: impl Iterator<Item = Result<String, dt_http::HttpError>>,
    mut handle: impl FnMut(&Value),
) -> Result<(), String> {
    for line in lines {
        let line = line.map_err(|error| error.to_string())?;
        let Some(data) = line.strip_prefix("data:").map(str::trim) else {
            continue;
        };
        if data == "[DONE]" {
            break;
        }
        if let Ok(event) = serde_json::from_str::<Value>(data) {
            handle(&event);
        }
    }
    Ok(())
}

impl InferenceProvider for HttpProvider {
    fn complete(
        &mut self,
        messages: &[ChatMessage],
        on_text: &mut dyn FnMut(&str),
    ) -> Result<ProviderReply, String> {
        let key = self.config.api_key.clone().unwrap_or_default();
        let (url, body, headers): (String, Value, Vec<(&str, String)>) = match self.config.kind {
            ProviderKind::Anthropic => (
                format!("{}/v1/messages", self.base()),
                anthropic_request(&self.config, messages),
                vec![
                    ("x-api-key", key),
                    ("anthropic-version", "2023-06-01".to_owned()),
                ],
            ),
            ProviderKind::OpenAi => (
                format!("{}/chat/completions", self.base()),
                openai_request(&self.config, messages),
                if key.is_empty() {
                    Vec::new()
                } else {
                    vec![("authorization", format!("Bearer {key}"))]
                },
            ),
            ProviderKind::Gemini => (
                format!(
                    "{}/v1beta/models/{}:streamGenerateContent?alt=sse",
                    self.base(),
                    self.config.model
                ),
                gemini_request(messages),
                vec![("x-goog-api-key", key)],
            ),
        };
        let headers: Vec<(&str, &str)> = headers
            .iter()
            .map(|(name, value)| (*name, value.as_str()))
            .collect();
        let lines = self
            .client
            .post_json_lines(&url, &headers, &body.to_string(), self.config.timeout)
            .map_err(|error| match error {
                dt_http::HttpError::Status { status, body } => {
                    let detail = serde_json::from_str::<Value>(&body)
                        .ok()
                        .and_then(|value| provider_error(&value))
                        .unwrap_or(body);
                    format!("the provider answered {status}: {detail}")
                }
                other => other.to_string(),
            })?;
        let mut collected = Collector::default();
        let kind = self.config.kind;
        read_events(lines, |event| match kind {
            ProviderKind::Anthropic => anthropic_event(event, &mut collected, on_text),
            ProviderKind::OpenAi => openai_event(event, &mut collected, on_text),
            ProviderKind::Gemini => gemini_event(event, &mut collected, on_text),
        })?;
        collected.finish()
    }
}
