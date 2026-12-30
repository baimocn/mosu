//! LLM client abstraction (`LlmClient`) and OpenAI-compatible HTTP client (`OpenAiCompatClient`).

use async_trait::async_trait;
use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};

/// A single message in an OpenAI-compatible chat completion request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChatMessage {
    /// Role name (`"system"`, `"user"`, or `"assistant"`).
    pub role: String,
    /// Message text content.
    pub content: String,
}

impl ChatMessage {
    /// Create a message with an explicit role and content.
    pub fn new(role: impl Into<String>, content: impl Into<String>) -> Self {
        Self {
            role: role.into(),
            content: content.into(),
        }
    }

    /// Create a `"system"` message.
    pub fn system(content: impl Into<String>) -> Self {
        Self::new("system", content)
    }

    /// Create a `"user"` message.
    pub fn user(content: impl Into<String>) -> Self {
        Self::new("user", content)
    }

    /// Create an `"assistant"` message.
    pub fn assistant(content: impl Into<String>) -> Self {
        Self::new("assistant", content)
    }
}

/// Asynchronous chat completion interface implemented by real and mock LLM backends.
#[async_trait]
pub trait LlmClient: Send + Sync {
    /// Send a sequence of chat messages and return the assistant reply text.
    async fn chat(&self, messages: &[ChatMessage]) -> Result<String>;
}

/// OpenAI-compatible `/chat/completions` HTTP client.
///
/// Works with OpenAI, DeepSeek, Moonshot, vLLM, Ollama, and any gateway implementing
/// the OpenAI Chat Completions protocol.
#[derive(Debug, Clone)]
pub struct OpenAiCompatClient {
    base_url: String,
    api_key: String,
    model: String,
    temperature: f32,
    max_tokens: u32,
    protocol: mosu_ai::Protocol,
}

impl OpenAiCompatClient {
    /// Create a new OpenAI-compatible client with custom `base_url`, `api_key`, and `model`.
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<Self> {
        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            model: model.into(),
            temperature: 0.8,
            max_tokens: 2048,
            protocol: mosu_ai::Protocol::OpenAiChat,
        })
    }

    /// Override the sampling temperature (default: `0.8`).
    pub fn with_temperature(mut self, temperature: f32) -> Self {
        self.temperature = temperature;
        self
    }

    /// Override `max_tokens` (default: `300`).
    pub fn with_max_tokens(mut self, max_tokens: u32) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// Select one of the unified OpenAI/Anthropic/Gemini protocols.
    pub fn with_protocol(mut self, protocol: mosu_ai::Protocol) -> Self {
        self.protocol = protocol;
        self
    }

    /// Configured endpoint URL for `/chat/completions`.
    pub fn completions_url(&self) -> String {
        format!("{}/chat/completions", self.base_url)
    }

    /// Configured model name.
    pub fn model(&self) -> &str {
        &self.model
    }

    /// Configured base URL (without trailing slash).
    pub fn base_url(&self) -> &str {
        &self.base_url
    }
}

#[async_trait]
impl LlmClient for OpenAiCompatClient {
    async fn chat(&self, messages: &[ChatMessage]) -> Result<String> {
        let client = mosu_ai::AiClient::new(&self.base_url, &self.api_key, self.protocol)
            .map_err(|e| MosuError::Other(format!("初始化 LLM 客户端失败: {e}")))?;
        let request = mosu_ai::CompletionRequest {
            model: self.model.clone(),
            messages: messages
                .iter()
                .map(|message| mosu_ai::Message {
                    role: match message.role.as_str() {
                        "system" => mosu_ai::Role::System,
                        "assistant" => mosu_ai::Role::Assistant,
                        _ => mosu_ai::Role::User,
                    },
                    content: message.content.clone(),
                    tool_calls: Vec::new(),
                    tool_call_id: None,
                    name: None,
                })
                .collect(),
            tools: Vec::new(),
            temperature: Some(self.temperature),
            max_tokens: Some(self.max_tokens),
            reasoning_effort: None,
        };
        let response = client
            .complete(request)
            .await
            .map_err(|e| MosuError::Other(format!("LLM request failed: {e}")))?;
        let content = response.content.trim().to_string();
        if content.is_empty() {
            return Err(MosuError::Parse(
                "LLM response contained no message content".into(),
            ));
        }
        Ok(content)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_client_normalizes_base_url() {
        let client =
            OpenAiCompatClient::new("https://api.example.com/v1/", "sk-test", "gpt-4o-mini")
                .unwrap()
                .with_temperature(0.5)
                .with_max_tokens(128);
        assert_eq!(client.base_url(), "https://api.example.com/v1");
        assert_eq!(
            client.completions_url(),
            "https://api.example.com/v1/chat/completions"
        );
        assert_eq!(client.model(), "gpt-4o-mini");
    }
}
