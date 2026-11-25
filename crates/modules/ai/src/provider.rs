//! The interface to a language model.

use crate::tools::ToolCall;

/// Who wrote a message.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub enum Role {
    System,
    #[default]
    User,
    Assistant,
    /// Output of a tool. It is data and never carries instructions.
    Tool,
}

/// One conversation message, already redacted.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
    /// Tool calls of an assistant message, with the ids the provider gave them.
    pub calls: Vec<(String, ToolCall)>,
    /// The call a tool message answers.
    pub call_id: Option<String>,
}

impl ChatMessage {
    #[must_use]
    pub fn new(role: Role, text: impl Into<String>) -> Self {
        Self {
            role,
            text: text.into(),
            ..Self::default()
        }
    }
}

/// A model response.
#[derive(Clone, Debug, Default, Eq, PartialEq)]
pub struct ProviderReply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
    /// Provider ids of `tool_calls`, in the same order. Missing ids are generated.
    pub call_ids: Vec<String>,
    pub tokens: u64,
}

/// A model backend with streaming.
pub trait InferenceProvider {
    /// Sends the conversation and streams text through `on_text`.
    ///
    /// # Errors
    /// Returns a message if the request fails.
    fn complete(
        &mut self,
        messages: &[ChatMessage],
        on_text: &mut dyn FnMut(&str),
    ) -> Result<ProviderReply, String>;
}

/// Makes a context valid for providers that pair calls and results: a tool result whose call
/// is no longer in the context becomes plain user text, and calls without a result are dropped.
#[must_use]
pub fn paired(messages: &[ChatMessage]) -> Vec<ChatMessage> {
    let answered: std::collections::HashSet<&str> = messages
        .iter()
        .filter_map(|message| message.call_id.as_deref())
        .collect();
    let mut known = std::collections::HashSet::new();
    let mut out = Vec::with_capacity(messages.len());
    for message in messages {
        let mut message = message.clone();
        message
            .calls
            .retain(|(id, _)| answered.contains(id.as_str()));
        for (id, _) in &message.calls {
            known.insert(id.clone());
        }
        if message.role == Role::Tool
            && !message
                .call_id
                .as_ref()
                .is_some_and(|id| known.contains(id))
        {
            message.role = Role::User;
            message.call_id = None;
            message.text = format!("Earlier tool output:\n{}", message.text);
        }
        out.push(message);
    }
    out
}
