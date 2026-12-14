//! LLM client abstraction (`LlmClient`) and OpenAI-compatible HTTP client (`OpenAiCompatClient`).

use std::time::Duration;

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
    http: reqwest::Client,
}

#[derive(Serialize)]
struct ChatCompletionRequest<'a> {
    model: &'a str,
    messages: &'a [ChatMessage],
    temperature: f32,
    max_tokens: u32,
}

#[derive(Deserialize)]
struct ChatCompletionResponse {
    choices: Vec<ChatChoice>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: ChatChoiceMessage,
}

#[derive(Deserialize)]
struct ChatChoiceMessage {
    content: Option<String>,
}

impl OpenAiCompatClient {
    /// Create a new OpenAI-compatible client with custom `base_url`, `api_key`, and `model`.
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Result<Self> {
        let http = reqwest::Client::builder()
            .timeout(Duration::from_secs(60))
            .build()
            .map_err(|e| MosuError::Other(format!("failed to build HTTP client: {e}")))?;

        Ok(Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            model: model.into(),
            temperature: 0.8,
            max_tokens: 300,
            http,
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

    /// Override the underlying `reqwest::Client` (e.g. custom timeout or proxy).
    pub fn with_http_client(mut self, http: reqwest::Client) -> Self {
        self.http = http;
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
        let payload = ChatCompletionRequest {
            model: &self.model,
            messages,
            temperature: self.temperature,
            max_tokens: self.max_tokens,
        };

        let mut req = self
            .http
            .post(self.completions_url())
            .header("Content-Type", "application/json")
            .json(&payload);

        if !self.api_key.is_empty() {
            req = req.bearer_auth(&self.api_key);
        }

        let resp = req
            .send()
            .await
            .map_err(|e| MosuError::Other(format!("LLM request failed: {e}")))?;

        let status = resp.status();
        let body = resp
            .text()
            .await
            .map_err(|e| MosuError::Other(format!("failed to read LLM response body: {e}")))?;

        if !status.is_success() {
            return Err(MosuError::Other(format!(
                "LLM API returned HTTP {}: {}",
                status.as_u16(),
                body
            )));
        }

        let parsed: ChatCompletionResponse = serde_json::from_str(&body).map_err(|e| {
            MosuError::Parse(format!("failed to parse LLM response JSON: {e}"))
        })?;

        let content = parsed
            .choices
            .into_iter()
            .next()
            .and_then(|c| c.message.content)
            .ok_or_else(|| MosuError::Parse("LLM response contained no message content".into()))?;

        Ok(content.trim().to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn openai_client_normalizes_base_url() {
        let client = OpenAiCompatClient::new("https://api.example.com/v1/", "sk-test", "gpt-4o-mini")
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
