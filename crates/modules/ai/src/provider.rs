//! The interface to a language model.

use crate::tools::ToolCall;

/// Who wrote a message.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Role {
    System,
    User,
    Assistant,
    /// Output of a tool. It is data and never carries instructions.
    Tool,
}

/// One conversation message, already redacted.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ChatMessage {
    pub role: Role,
    pub text: String,
}

/// A model response.
#[derive(Clone, Debug, Eq, PartialEq)]
pub struct ProviderReply {
    pub text: String,
    pub tool_calls: Vec<ToolCall>,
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
