//! Unified, streaming-capable transport for the four LLM wire protocols used by Mosu.
//!
//! The crate deliberately contains no provider-specific product logic. Agent, Bot,
//! analytics summaries and clone workflows all call the same request/response model.

use futures_util::StreamExt;
use reqwest::{Client, Response};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use thiserror::Error;

pub mod store;

pub use store::{
    ActionAuditRecord, AiStore, Conversation, ConversationSummary, ExecutionEvent,
    ExecutionOutcome, ExecutionUpdate, MemoryCandidate, Scope, StoreError, SummaryEntry,
    SummaryFacet, TaskCheckpoint, TaskPlanSource, TaskRecord, TaskStatus, TaskStep, TaskStepKind,
    TaskStepStatus, Turn, TurnStatus,
};

/// Supported wire protocols.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Protocol {
    #[default]
    OpenAiChat,
    OpenAiResponses,
    AnthropicMessages,
    GeminiNative,
}

impl Protocol {
    pub const ALL: [Self; 4] = [
        Self::OpenAiChat,
        Self::OpenAiResponses,
        Self::AnthropicMessages,
        Self::GeminiNative,
    ];

    #[must_use]
    pub const fn label(self) -> &'static str {
        match self {
            Self::OpenAiChat => "OpenAI Chat",
            Self::OpenAiResponses => "OpenAI Responses",
            Self::AnthropicMessages => "Anthropic Messages",
            Self::GeminiNative => "Gemini Native",
        }
    }
}

/// Conversation role in a provider-neutral request.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Role {
    System,
    User,
    Assistant,
    Tool,
}

/// Tool call emitted by an assistant turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// Provider-neutral chat message.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Message {
    pub role: Role,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<ToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl Message {
    #[must_use]
    pub fn system(content: impl Into<String>) -> Self {
        Self::text(Role::System, content)
    }

    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self::text(Role::User, content)
    }

    #[must_use]
    pub fn assistant(content: impl Into<String>, tool_calls: Vec<ToolCall>) -> Self {
        Self {
            role: Role::Assistant,
            content: content.into(),
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    #[must_use]
    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: Role::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }

    fn text(role: Role, content: impl Into<String>) -> Self {
        Self {
            role,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }
}

/// Function/tool schema exposed to a model.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ToolDefinition {
    pub name: String,
    pub description: String,
    pub parameters: Value,
}

/// Normalized token usage.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Usage {
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// Provider-neutral completion request.
#[derive(Debug, Clone)]
pub struct CompletionRequest {
    pub model: String,
    pub messages: Vec<Message>,
    pub tools: Vec<ToolDefinition>,
    pub temperature: Option<f32>,
    pub max_tokens: Option<u32>,
    /// Optional reasoning depth (`low`, `medium`, `high`, `max`, `xhigh`, `off`).
    pub reasoning_effort: Option<String>,
}

impl CompletionRequest {
    #[must_use]
    pub fn new(model: impl Into<String>, messages: Vec<Message>) -> Self {
        Self {
            model: model.into(),
            messages,
            tools: Vec::new(),
            temperature: None,
            max_tokens: None,
            reasoning_effort: None,
        }
    }
}

/// Provider-neutral completion response.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct CompletionResponse {
    pub content: String,
    pub reasoning: String,
    pub tool_calls: Vec<ToolCall>,
    pub usage: Usage,
}

/// Incremental event emitted while streaming a response.
#[derive(Debug, Clone, PartialEq)]
pub enum StreamEvent {
    TextDelta(String),
    ReasoningDelta(String),
    ToolCallDelta {
        index: usize,
        id: Option<String>,
        name: Option<String>,
        arguments_delta: String,
    },
    Usage(Usage),
    Done,
}

/// Errors surfaced by the unified transport.
#[derive(Debug, Error)]
pub enum AiError {
    #[error("HTTP request failed: {0}")]
    Http(#[from] reqwest::Error),
    #[error("HTTP request failed: {0}")]
    Transport(String),
    #[error("LLM endpoint returned HTTP {status}: {body}")]
    Status { status: u16, body: String },
    #[error("invalid LLM response: {0}")]
    Parse(String),
    #[error("unsupported AI capability: {0}")]
    Unsupported(String),
}

pub type Result<T> = std::result::Result<T, AiError>;

/// Unified client for one endpoint and protocol.
#[derive(Debug, Clone)]
pub struct AiClient {
    client: Client,
    base_url: String,
    api_key: String,
    protocol: Protocol,
}

impl AiClient {
    /// Creates a client. `base_url` may end at the host, `/v1`, or `/v1beta`.
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        protocol: Protocol,
    ) -> Result<Self> {
        let base_url = base_url.into().trim().trim_end_matches('/').to_string();
        if base_url.is_empty() {
            return Err(AiError::Unsupported("base URL is empty".to_string()));
        }
        let client = Client::builder()
            .user_agent("Mosu/2")
            .connect_timeout(std::time::Duration::from_secs(15))
            .read_timeout(std::time::Duration::from_secs(120))
            .build()?;
        Ok(Self {
            client,
            base_url,
            api_key: api_key.into(),
            protocol,
        })
    }

    fn redact(&self, text: &str) -> String {
        let key = self.api_key.trim();
        if key.is_empty() {
            text.to_string()
        } else {
            text.replace(key, "[REDACTED]")
        }
    }

    #[must_use]
    pub const fn protocol(&self) -> Protocol {
        self.protocol
    }

    /// Executes one non-streaming completion.
    pub async fn complete(&self, request: CompletionRequest) -> Result<CompletionResponse> {
        let body = self.request_body(&request, false)?;
        let response = self.send(&request.model, body, false).await?;
        let raw = response
            .text()
            .await
            .map_err(|error| AiError::Transport(self.redact(&error.to_string())))?;
        let value: Value = serde_json::from_str(&raw).map_err(|error| {
            let preview: String = raw.chars().take(1_000).collect();
            AiError::Parse(self.redact(&format!("{error}; body={preview}")))
        })?;
        self.parse_response(&value)
    }

    /// Streams text/reasoning deltas through `on_event` and returns the aggregated response.
    pub async fn stream<F>(
        &self,
        request: CompletionRequest,
        mut on_event: F,
    ) -> Result<CompletionResponse>
    where
        F: FnMut(StreamEvent) + Send,
    {
        let body = self.request_body(&request, true)?;
        let response = self.send(&request.model, body, true).await?;
        let mut bytes = response.bytes_stream();
        let mut buffer = Vec::<u8>::new();
        let mut aggregated = CompletionResponse::default();
        while let Some(chunk) = bytes.next().await {
            let chunk =
                chunk.map_err(|error| AiError::Transport(self.redact(&error.to_string())))?;
            buffer.extend_from_slice(&chunk);
            while let Some((event_end, next_start)) = sse_byte_boundary(&buffer) {
                let event = String::from_utf8_lossy(&buffer[..event_end]).into_owned();
                buffer.drain(..next_start);
                self.process_sse_event(&event, &mut aggregated, &mut on_event)?;
            }
        }
        if !buffer.is_empty() {
            let tail = String::from_utf8_lossy(&buffer);
            if !tail.trim().is_empty() {
                self.process_sse_event(&tail, &mut aggregated, &mut on_event)?;
            }
        }
        finalize_stream_tool_calls(&mut aggregated);
        on_event(StreamEvent::Done);
        Ok(aggregated)
    }

    fn request_body(&self, request: &CompletionRequest, stream: bool) -> Result<Value> {
        match self.protocol {
            Protocol::OpenAiChat => Ok(openai_chat_body(request, stream)),
            Protocol::OpenAiResponses => Ok(openai_responses_body(request, stream)),
            Protocol::AnthropicMessages => Ok(anthropic_body(request, stream)),
            Protocol::GeminiNative => Ok(gemini_body(request)),
        }
    }

    async fn send(&self, model: &str, body: Value, stream: bool) -> Result<Response> {
        let mut builder = match self.protocol {
            Protocol::OpenAiChat => self
                .client
                .post(format!("{}/chat/completions", normalize_v1(&self.base_url))),
            Protocol::OpenAiResponses => self
                .client
                .post(format!("{}/responses", normalize_v1(&self.base_url))),
            Protocol::AnthropicMessages => self
                .client
                .post(format!("{}/messages", normalize_v1(&self.base_url)))
                .header("anthropic-version", "2023-06-01"),
            Protocol::GeminiNative => {
                self.client
                    .post(gemini_url(&self.base_url, model, stream, &self.api_key))
            }
        };
        builder = match self.protocol {
            Protocol::OpenAiChat | Protocol::OpenAiResponses => {
                if self.api_key.trim().is_empty() {
                    builder
                } else {
                    builder.bearer_auth(self.api_key.trim())
                }
            }
            Protocol::AnthropicMessages => {
                if self.api_key.trim().is_empty() {
                    builder
                } else {
                    builder.header("x-api-key", self.api_key.trim())
                }
            }
            Protocol::GeminiNative => builder,
        };
        let response = builder
            .json(&body)
            .send()
            .await
            .map_err(|error| AiError::Transport(self.redact(&error.to_string())))?;
        let status = response.status();
        if !status.is_success() {
            let body = response.text().await.unwrap_or_default();
            let body: String = self.redact(&body).chars().take(2_000).collect();
            return Err(AiError::Status {
                status: status.as_u16(),
                body,
            });
        }
        Ok(response)
    }

    fn parse_response(&self, value: &Value) -> Result<CompletionResponse> {
        match self.protocol {
            Protocol::OpenAiChat => parse_openai_chat_response(value),
            Protocol::OpenAiResponses => parse_openai_responses_response(value),
            Protocol::AnthropicMessages => parse_anthropic_response(value),
            Protocol::GeminiNative => parse_gemini_response(value),
        }
    }

    fn process_sse_event<F>(
        &self,
        raw: &str,
        aggregated: &mut CompletionResponse,
        on_event: &mut F,
    ) -> Result<()>
    where
        F: FnMut(StreamEvent) + Send,
    {
        let data = raw
            .lines()
            .filter_map(|line| line.strip_prefix("data:"))
            .map(str::trim)
            .collect::<Vec<_>>()
            .join("\n");
        if data.trim().is_empty() || data.trim() == "[DONE]" {
            return Ok(());
        }
        let value: Value = match serde_json::from_str(&data) {
            Ok(value) => value,
            Err(_) => return Ok(()),
        };
        match self.protocol {
            Protocol::OpenAiChat => parse_openai_chat_stream(&value, aggregated, on_event),
            Protocol::OpenAiResponses => {
                parse_openai_responses_stream(&value, aggregated, on_event)
            }
            Protocol::AnthropicMessages => parse_anthropic_stream(&value, aggregated, on_event),
            Protocol::GeminiNative => parse_gemini_stream(&value, aggregated, on_event),
        }
        Ok(())
    }
}

#[cfg(test)]
fn sse_boundary(buffer: &str) -> Option<(usize, usize)> {
    sse_byte_boundary(buffer.as_bytes())
}

fn sse_byte_boundary(buffer: &[u8]) -> Option<(usize, usize)> {
    let lf = buffer
        .windows(2)
        .position(|w| w == b"\n\n")
        .map(|index| (index, index + 2));
    let crlf = buffer
        .windows(4)
        .position(|w| w == b"\r\n\r\n")
        .map(|index| (index, index + 4));
    match (lf, crlf) {
        (Some(a), Some(b)) => Some(if a.0 <= b.0 { a } else { b }),
        (Some(a), None) => Some(a),
        (None, Some(b)) => Some(b),
        (None, None) => None,
    }
}

fn normalize_v1(base: &str) -> String {
    if base.ends_with("/v1") {
        base.to_string()
    } else {
        format!("{base}/v1")
    }
}

fn gemini_url(base: &str, model: &str, stream: bool, api_key: &str) -> String {
    let root = if base.contains("/v1beta") {
        base.to_string()
    } else {
        format!("{base}/v1beta")
    };
    let method = if stream {
        "streamGenerateContent?alt=sse"
    } else {
        "generateContent"
    };
    let separator = if method.contains('?') { '&' } else { '?' };
    if api_key.trim().is_empty() {
        format!("{root}/models/{model}:{method}")
    } else {
        format!("{root}/models/{model}:{method}{separator}key={api_key}")
    }
}

fn openai_chat_body(request: &CompletionRequest, stream: bool) -> Value {
    let messages = request
        .messages
        .iter()
        .map(|message| {
            let mut object = json!({
                "role": match message.role {
                    Role::System => "system",
                    Role::User => "user",
                    Role::Assistant => "assistant",
                    Role::Tool => "tool",
                },
                "content": message.content,
            });
            if !message.tool_calls.is_empty() {
                object["tool_calls"] = Value::Array(
                    message
                        .tool_calls
                        .iter()
                        .map(|call| {
                            json!({
                                "id": call.id,
                                "type": "function",
                                "function": {
                                    "name": call.name,
                                    "arguments": serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".to_string()),
                                }
                            })
                        })
                        .collect(),
                );
            }
            if let Some(id) = &message.tool_call_id {
                object["tool_call_id"] = Value::String(id.clone());
            }
            if let Some(name) = &message.name {
                object["name"] = Value::String(name.clone());
            }
            object
        })
        .collect::<Vec<_>>();
    let mut body = json!({
        "model": request.model,
        "messages": messages,
        "stream": stream,
    });
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if let Some(max_tokens) = request.max_tokens {
        body["max_tokens"] = json!(max_tokens);
    }
    if let Some(effort) = request
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && !matches!(s.to_ascii_lowercase().as_str(), "auto" | "off" | "none")
        })
    {
        body["reasoning_effort"] = json!(effort);
    }
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "type": "function",
                        "function": {
                            "name": tool.name,
                            "description": tool.description,
                            "parameters": tool.parameters,
                        }
                    })
                })
                .collect(),
        );
    }
    body
}

fn openai_responses_body(request: &CompletionRequest, stream: bool) -> Value {
    let mut instructions = Vec::new();
    let mut input = Vec::new();
    for message in &request.messages {
        match message.role {
            Role::System => instructions.push(message.content.clone()),
            Role::Tool => input.push(json!({
                "type": "function_call_output",
                "call_id": message.tool_call_id.clone().unwrap_or_default(),
                "output": message.content,
            })),
            Role::Assistant if !message.tool_calls.is_empty() => {
                if !message.content.is_empty() {
                    input.push(json!({
                        "role": "assistant",
                        "content": [{ "type": "output_text", "text": message.content }]
                    }));
                }
                for call in &message.tool_calls {
                    input.push(json!({
                        "type": "function_call",
                        "call_id": call.id,
                        "name": call.name,
                        "arguments": serde_json::to_string(&call.arguments).unwrap_or_else(|_| "{}".to_string()),
                    }));
                }
            }
            Role::User | Role::Assistant => input.push(json!({
                "role": if message.role == Role::User { "user" } else { "assistant" },
                "content": [{
                    "type": if message.role == Role::User { "input_text" } else { "output_text" },
                    "text": message.content,
                }]
            })),
        }
    }
    let mut body = json!({
        "model": request.model,
        "input": input,
        "stream": stream,
    });
    if !instructions.is_empty() {
        body["instructions"] = json!(instructions.join("\n\n"));
    }
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if let Some(max_tokens) = request.max_tokens {
        body["max_output_tokens"] = json!(max_tokens);
    }
    if let Some(effort) = request
        .reasoning_effort
        .as_deref()
        .map(str::trim)
        .filter(|s| {
            !s.is_empty() && !matches!(s.to_ascii_lowercase().as_str(), "auto" | "off" | "none")
        })
    {
        body["reasoning"] = json!({ "effort": effort });
    }
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "type": "function",
                        "name": tool.name,
                        "description": tool.description,
                        "parameters": tool.parameters,
                    })
                })
                .collect(),
        );
    }
    body
}

fn anthropic_body(request: &CompletionRequest, stream: bool) -> Value {
    let system = request
        .messages
        .iter()
        .filter(|message| message.role == Role::System)
        .map(|message| message.content.clone())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut messages = Vec::new();
    for message in request
        .messages
        .iter()
        .filter(|message| message.role != Role::System)
    {
        match message.role {
            Role::Tool => messages.push(json!({
                "role": "user",
                "content": [{
                    "type": "tool_result",
                    "tool_use_id": message.tool_call_id.clone().unwrap_or_default(),
                    "content": message.content,
                }]
            })),
            Role::Assistant if !message.tool_calls.is_empty() => {
                let mut content = Vec::new();
                if !message.content.is_empty() {
                    content.push(json!({ "type": "text", "text": message.content }));
                }
                for call in &message.tool_calls {
                    content.push(json!({
                        "type": "tool_use",
                        "id": call.id,
                        "name": call.name,
                        "input": call.arguments,
                    }));
                }
                messages.push(json!({ "role": "assistant", "content": content }));
            }
            Role::User | Role::Assistant => messages.push(json!({
                "role": if message.role == Role::User { "user" } else { "assistant" },
                "content": message.content,
            })),
            Role::System => {}
        }
    }
    let mut body = json!({
        "model": request.model,
        "max_tokens": request.max_tokens.unwrap_or(4096),
        "messages": messages,
        "stream": stream,
    });
    if !system.is_empty() {
        body["system"] = json!(system);
    }
    if let Some(temperature) = request.temperature {
        body["temperature"] = json!(temperature);
    }
    if !request.tools.is_empty() {
        body["tools"] = Value::Array(
            request
                .tools
                .iter()
                .map(|tool| {
                    json!({
                        "name": tool.name,
                        "description": tool.description,
                        "input_schema": tool.parameters,
                    })
                })
                .collect(),
        );
    }
    body
}

fn gemini_body(request: &CompletionRequest) -> Value {
    let system = request
        .messages
        .iter()
        .filter(|message| message.role == Role::System)
        .map(|message| message.content.clone())
        .collect::<Vec<_>>()
        .join("\n\n");
    let mut contents = Vec::new();
    for message in request
        .messages
        .iter()
        .filter(|message| message.role != Role::System)
    {
        match message.role {
            Role::Tool => contents.push(json!({
                "role": "user",
                "parts": [{
                    "functionResponse": {
                        "name": message.name.clone().unwrap_or_default(),
                        "response": { "result": message.content },
                    }
                }]
            })),
            Role::Assistant if !message.tool_calls.is_empty() => {
                let mut parts = Vec::new();
                if !message.content.is_empty() {
                    parts.push(json!({ "text": message.content }));
                }
                for call in &message.tool_calls {
                    parts.push(json!({
                        "functionCall": {
                            "name": call.name,
                            "args": call.arguments,
                        }
                    }));
                }
                contents.push(json!({ "role": "model", "parts": parts }));
            }
            Role::User | Role::Assistant => contents.push(json!({
                "role": if message.role == Role::User { "user" } else { "model" },
                "parts": [{ "text": message.content }]
            })),
            Role::System => {}
        }
    }
    let mut body = json!({ "contents": contents });
    if !system.is_empty() {
        body["systemInstruction"] = json!({ "parts": [{ "text": system }] });
    }
    if let Some(temperature) = request.temperature {
        body["generationConfig"] = json!({ "temperature": temperature });
    }
    if let Some(max_tokens) = request.max_tokens {
        body["generationConfig"]["maxOutputTokens"] = json!(max_tokens);
    }
    if !request.tools.is_empty() {
        body["tools"] = json!([{
            "functionDeclarations": request.tools.iter().map(|tool| json!({
                "name": tool.name,
                "description": tool.description,
                "parameters": tool.parameters,
            })).collect::<Vec<_>>()
        }]);
    }
    body
}

fn parse_openai_chat_response(value: &Value) -> Result<CompletionResponse> {
    let message = value
        .pointer("/choices/0/message")
        .ok_or_else(|| AiError::Parse("missing choices[0].message".to_string()))?;
    let mut response = CompletionResponse {
        content: message
            .get("content")
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        reasoning: message
            .get("reasoning_content")
            .or_else(|| message.get("reasoning"))
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string(),
        usage: Usage {
            prompt_tokens: value
                .pointer("/usage/prompt_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: value
                .pointer("/usage/completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
        ..CompletionResponse::default()
    };
    if let Some(calls) = message.get("tool_calls").and_then(Value::as_array) {
        for call in calls {
            let id = call.get("id").and_then(Value::as_str).unwrap_or_default();
            let function = call.get("function");
            let name = function
                .and_then(|value| value.get("name"))
                .and_then(Value::as_str)
                .unwrap_or_default();
            let arguments = function
                .and_then(|value| value.get("arguments"))
                .cloned()
                .unwrap_or_else(|| json!({}));
            if !name.is_empty() {
                response.tool_calls.push(ToolCall {
                    id: id.to_string(),
                    name: name.to_string(),
                    arguments: match arguments {
                        Value::String(raw) => {
                            serde_json::from_str(&raw).unwrap_or_else(|_| json!({}))
                        }
                        other => other,
                    },
                });
            }
        }
    }
    Ok(response)
}

fn parse_openai_responses_response(value: &Value) -> Result<CompletionResponse> {
    let mut response = CompletionResponse {
        usage: Usage {
            prompt_tokens: value
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: value
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
        ..CompletionResponse::default()
    };
    if let Some(text) = value.get("output_text").and_then(Value::as_str) {
        response.content.push_str(text);
    }
    if let Some(output) = value.get("output").and_then(Value::as_array) {
        for item in output {
            match item.get("type").and_then(Value::as_str).unwrap_or_default() {
                "message" => {
                    if let Some(parts) = item.get("content").and_then(Value::as_array) {
                        for part in parts {
                            if let Some(text) = part.get("text").and_then(Value::as_str) {
                                response.content.push_str(text);
                            }
                        }
                    }
                }
                "function_call" => {
                    let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
                    if !name.is_empty() {
                        let raw = item
                            .get("arguments")
                            .and_then(Value::as_str)
                            .unwrap_or("{}");
                        response.tool_calls.push(ToolCall {
                            id: item
                                .get("call_id")
                                .or_else(|| item.get("id"))
                                .and_then(Value::as_str)
                                .unwrap_or_default()
                                .to_string(),
                            name: name.to_string(),
                            arguments: serde_json::from_str(raw).unwrap_or_else(|_| json!({})),
                        });
                    }
                }
                "reasoning" => {
                    if let Some(parts) = item.get("summary").and_then(Value::as_array) {
                        for part in parts {
                            if let Some(text) = part.get("text").and_then(Value::as_str) {
                                response.reasoning.push_str(text);
                            }
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if response.content.is_empty() && response.tool_calls.is_empty() {
        return Err(AiError::Parse(
            "Responses payload has no text or tool output".to_string(),
        ));
    }
    Ok(response)
}

fn parse_anthropic_response(value: &Value) -> Result<CompletionResponse> {
    let mut response = CompletionResponse {
        usage: Usage {
            prompt_tokens: value
                .pointer("/usage/input_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: value
                .pointer("/usage/output_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
        ..CompletionResponse::default()
    };
    let content = value
        .get("content")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::Parse("missing Anthropic content array".to_string()))?;
    for block in content {
        match block
            .get("type")
            .and_then(Value::as_str)
            .unwrap_or_default()
        {
            "text" => response.content.push_str(
                block
                    .get("text")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            "thinking" => response.reasoning.push_str(
                block
                    .get("thinking")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ),
            "tool_use" => response.tool_calls.push(ToolCall {
                id: block
                    .get("id")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                name: block
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                arguments: block.get("input").cloned().unwrap_or_else(|| json!({})),
            }),
            _ => {}
        }
    }
    Ok(response)
}

fn parse_gemini_response(value: &Value) -> Result<CompletionResponse> {
    let candidate = value
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
        .ok_or_else(|| AiError::Parse("missing Gemini candidates[0].content.parts".to_string()))?;
    let mut response = CompletionResponse {
        usage: Usage {
            prompt_tokens: value
                .pointer("/usageMetadata/promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: value
                .pointer("/usageMetadata/candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        },
        ..CompletionResponse::default()
    };
    for part in candidate {
        if let Some(text) = part.get("text").and_then(Value::as_str) {
            if part.get("thought").and_then(Value::as_bool) == Some(true) {
                response.reasoning.push_str(text);
            } else {
                response.content.push_str(text);
            }
        }
        if let Some(call) = part.get("functionCall") {
            response.tool_calls.push(ToolCall {
                id: format!("gemini_{}", response.tool_calls.len()),
                name: call
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                arguments: call.get("args").cloned().unwrap_or_else(|| json!({})),
            });
        }
    }
    Ok(response)
}

fn parse_openai_chat_stream<F>(value: &Value, aggregated: &mut CompletionResponse, on_event: &mut F)
where
    F: FnMut(StreamEvent) + Send,
{
    if let Some(usage) = value.get("usage") {
        aggregated.usage = Usage {
            prompt_tokens: usage
                .get("prompt_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: usage
                .get("completion_tokens")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        };
        on_event(StreamEvent::Usage(aggregated.usage.clone()));
    }
    let Some(delta) = value.pointer("/choices/0/delta") else {
        return;
    };
    if let Some(text) = delta.get("content").and_then(Value::as_str)
        && !text.is_empty()
    {
        aggregated.content.push_str(text);
        on_event(StreamEvent::TextDelta(text.to_string()));
    }
    if let Some(text) = delta
        .get("reasoning_content")
        .or_else(|| delta.get("reasoning"))
        .and_then(Value::as_str)
        && !text.is_empty()
    {
        aggregated.reasoning.push_str(text);
        on_event(StreamEvent::ReasoningDelta(text.to_string()));
    }
    if let Some(calls) = delta.get("tool_calls").and_then(Value::as_array) {
        for (position, call) in calls.iter().enumerate() {
            let index = call
                .get("index")
                .and_then(Value::as_u64)
                .map(|index| index as usize)
                .unwrap_or(position);
            let function = call.get("function");
            let id = call
                .get("id")
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let name = function
                .and_then(|value| value.get("name"))
                .and_then(Value::as_str)
                .map(ToString::to_string);
            let arguments_delta = function
                .and_then(|value| value.get("arguments"))
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string();
            merge_stream_tool_call(
                aggregated,
                index,
                id.as_deref(),
                name.as_deref(),
                &arguments_delta,
            );
            on_event(StreamEvent::ToolCallDelta {
                index,
                id,
                name,
                arguments_delta,
            });
        }
    }
}

fn merge_stream_tool_call(
    aggregated: &mut CompletionResponse,
    index: usize,
    id: Option<&str>,
    name: Option<&str>,
    arguments_delta: &str,
) {
    while aggregated.tool_calls.len() <= index {
        aggregated.tool_calls.push(ToolCall {
            id: String::new(),
            name: String::new(),
            arguments: Value::String(String::new()),
        });
    }
    let call = &mut aggregated.tool_calls[index];
    if let Some(id) = id.filter(|id| !id.is_empty()) {
        call.id = id.to_string();
    }
    if let Some(name) = name.filter(|name| !name.is_empty()) {
        call.name.push_str(name);
    }
    if let Value::String(raw) = &mut call.arguments {
        raw.push_str(arguments_delta);
    } else if !arguments_delta.is_empty() {
        call.arguments = Value::String(arguments_delta.to_string());
    }
}

fn finalize_stream_tool_calls(aggregated: &mut CompletionResponse) {
    aggregated.tool_calls.retain(|call| !call.name.is_empty());
    for call in &mut aggregated.tool_calls {
        if let Value::String(raw) = &call.arguments {
            call.arguments = if raw.trim().is_empty() {
                json!({})
            } else {
                serde_json::from_str(raw).unwrap_or_else(|_| json!({}))
            };
        }
    }
}

fn parse_openai_responses_stream<F>(
    value: &Value,
    aggregated: &mut CompletionResponse,
    on_event: &mut F,
) where
    F: FnMut(StreamEvent) + Send,
{
    let kind = value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default();
    match kind {
        "response.output_text.delta" => {
            if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                aggregated.content.push_str(delta);
                on_event(StreamEvent::TextDelta(delta.to_string()));
            }
        }
        "response.reasoning_summary_text.delta" => {
            if let Some(delta) = value.get("delta").and_then(Value::as_str) {
                aggregated.reasoning.push_str(delta);
                on_event(StreamEvent::ReasoningDelta(delta.to_string()));
            }
        }
        "response.completed" => {
            if let Some(usage) = value.pointer("/response/usage") {
                aggregated.usage = Usage {
                    prompt_tokens: usage
                        .get("input_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                    completion_tokens: usage
                        .get("output_tokens")
                        .and_then(Value::as_u64)
                        .unwrap_or(0),
                };
                on_event(StreamEvent::Usage(aggregated.usage.clone()));
            }
        }
        "response.output_item.done" => {
            if let Some(item) = value.get("item")
                && item.get("type").and_then(Value::as_str) == Some("function_call")
            {
                let name = item.get("name").and_then(Value::as_str).unwrap_or_default();
                if !name.is_empty() {
                    let raw = item
                        .get("arguments")
                        .and_then(Value::as_str)
                        .unwrap_or("{}");
                    aggregated.tool_calls.push(ToolCall {
                        id: item
                            .get("call_id")
                            .or_else(|| item.get("id"))
                            .and_then(Value::as_str)
                            .unwrap_or_default()
                            .to_string(),
                        name: name.to_string(),
                        arguments: serde_json::from_str(raw).unwrap_or_else(|_| json!({})),
                    });
                }
            }
        }
        _ => {}
    }
}

fn parse_anthropic_stream<F>(value: &Value, aggregated: &mut CompletionResponse, on_event: &mut F)
where
    F: FnMut(StreamEvent) + Send,
{
    match value
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or_default()
    {
        "content_block_start" => {
            if let Some(block) = value.get("content_block")
                && block.get("type").and_then(Value::as_str) == Some("tool_use")
            {
                let index = value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                let id = block.get("id").and_then(Value::as_str);
                let name = block.get("name").and_then(Value::as_str);
                let initial_args = block
                    .get("input")
                    .filter(|v| v.as_object().is_some_and(|map| !map.is_empty()))
                    .and_then(|v| serde_json::to_string(v).ok())
                    .unwrap_or_default();
                merge_stream_tool_call(aggregated, index, id, name, &initial_args);
                on_event(StreamEvent::ToolCallDelta {
                    index,
                    id: id.map(ToString::to_string),
                    name: name.map(ToString::to_string),
                    arguments_delta: initial_args,
                });
            }
        }
        "content_block_delta" => {
            let delta = value.get("delta").unwrap_or(&Value::Null);
            match delta
                .get("type")
                .and_then(Value::as_str)
                .unwrap_or_default()
            {
                "text_delta" => {
                    if let Some(text) = delta.get("text").and_then(Value::as_str) {
                        aggregated.content.push_str(text);
                        on_event(StreamEvent::TextDelta(text.to_string()));
                    }
                }
                "thinking_delta" => {
                    if let Some(text) = delta.get("thinking").and_then(Value::as_str) {
                        aggregated.reasoning.push_str(text);
                        on_event(StreamEvent::ReasoningDelta(text.to_string()));
                    }
                }
                "input_json_delta" => {
                    if let Some(text) = delta.get("partial_json").and_then(Value::as_str) {
                        let index =
                            value.get("index").and_then(Value::as_u64).unwrap_or(0) as usize;
                        merge_stream_tool_call(aggregated, index, None, None, text);
                        on_event(StreamEvent::ToolCallDelta {
                            index,
                            id: None,
                            name: None,
                            arguments_delta: text.to_string(),
                        });
                    }
                }
                _ => {}
            }
        }
        "message_start" => {
            if let Some(usage) = value.pointer("/message/usage") {
                aggregated.usage.prompt_tokens = usage
                    .get("input_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(0);
            }
        }
        "message_delta" => {
            if let Some(usage) = value.get("usage") {
                aggregated.usage.completion_tokens = usage
                    .get("output_tokens")
                    .and_then(Value::as_u64)
                    .unwrap_or(aggregated.usage.completion_tokens);
                on_event(StreamEvent::Usage(aggregated.usage.clone()));
            }
        }
        _ => {}
    }
}

fn parse_gemini_stream<F>(value: &Value, aggregated: &mut CompletionResponse, on_event: &mut F)
where
    F: FnMut(StreamEvent) + Send,
{
    if let Some(usage) = value.get("usageMetadata") {
        aggregated.usage = Usage {
            prompt_tokens: usage
                .get("promptTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0),
            completion_tokens: usage
                .get("candidatesTokenCount")
                .and_then(Value::as_u64)
                .unwrap_or(0),
        };
    }
    if let Some(parts) = value
        .pointer("/candidates/0/content/parts")
        .and_then(Value::as_array)
    {
        for part in parts {
            if let Some(text) = part.get("text").and_then(Value::as_str)
                && !text.is_empty()
            {
                if part.get("thought").and_then(Value::as_bool) == Some(true) {
                    aggregated.reasoning.push_str(text);
                    on_event(StreamEvent::ReasoningDelta(text.to_string()));
                } else {
                    aggregated.content.push_str(text);
                    on_event(StreamEvent::TextDelta(text.to_string()));
                }
            }
            if let Some(call) = part.get("functionCall") {
                let name = call
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string();
                if !name.is_empty() {
                    let index = aggregated.tool_calls.len();
                    let id = format!("gemini_{index}");
                    let args = call.get("args").cloned().unwrap_or_else(|| json!({}));
                    let args_str =
                        serde_json::to_string(&args).unwrap_or_else(|_| "{}".to_string());
                    aggregated.tool_calls.push(ToolCall {
                        id: id.clone(),
                        name: name.clone(),
                        arguments: args,
                    });
                    on_event(StreamEvent::ToolCallDelta {
                        index,
                        id: Some(id),
                        name: Some(name),
                        arguments_delta: args_str,
                    });
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpListener;

    #[test]
    fn all_protocol_request_shapes_are_constructed() {
        let request = CompletionRequest {
            model: "test-model".to_string(),
            messages: vec![
                Message::system("system"),
                Message::user("hello"),
                Message::assistant(
                    "calling",
                    vec![ToolCall {
                        id: "call_1".to_string(),
                        name: "lookup".to_string(),
                        arguments: json!({"q":"rust"}),
                    }],
                ),
                Message::tool_result("call_1", "lookup", "{\"ok\":true}"),
            ],
            tools: vec![ToolDefinition {
                name: "lookup".to_string(),
                description: "lookup".to_string(),
                parameters: json!({"type":"object"}),
            }],
            temperature: Some(0.2),
            max_tokens: Some(1024),
            reasoning_effort: Some("high".to_string()),
        };
        for protocol in Protocol::ALL {
            let client = AiClient::new("https://api.example.com/v1", "key", protocol).unwrap();
            let body = client.request_body(&request, false).unwrap();
            assert!(body.is_object());
        }
    }

    #[test]
    fn parses_all_non_stream_response_shapes() {
        let chat = parse_openai_chat_response(&json!({
            "choices": [{"message": {"content": "chat", "tool_calls": []}}],
            "usage": {"prompt_tokens": 1, "completion_tokens": 2}
        }))
        .unwrap();
        assert_eq!(chat.content, "chat");

        let responses = parse_openai_responses_response(&json!({
            "output": [{"type": "message", "content": [{"type": "output_text", "text": "resp"}]}],
            "usage": {"input_tokens": 3, "output_tokens": 4}
        }))
        .unwrap();
        assert_eq!(responses.content, "resp");

        let anthropic = parse_anthropic_response(&json!({
            "content": [{"type": "text", "text": "claude"}],
            "usage": {"input_tokens": 5, "output_tokens": 6}
        }))
        .unwrap();
        assert_eq!(anthropic.content, "claude");

        let gemini = parse_gemini_response(&json!({
            "candidates": [{"content": {"parts": [{"text": "gem"}]}}],
            "usageMetadata": {"promptTokenCount": 7, "candidatesTokenCount": 8}
        }))
        .unwrap();
        assert_eq!(gemini.content, "gem");
    }

    #[test]
    fn sse_boundaries_handle_lf_and_crlf() {
        assert_eq!(sse_boundary("data: a\n\nrest"), Some((7, 9)));
        assert_eq!(sse_boundary("data: a\r\n\r\nrest"), Some((7, 11)));
        assert_eq!(sse_boundary("partial"), None);
    }

    #[test]
    fn parses_openai_chat_stream_text_and_usage() {
        let mut response = CompletionResponse::default();
        let mut events = Vec::new();
        parse_openai_chat_stream(
            &json!({"choices":[{"delta":{"content":"a"}}]}),
            &mut response,
            &mut |event| events.push(event),
        );
        parse_openai_chat_stream(
            &json!({"choices":[{"delta":{"content":"b"}}],"usage":{"prompt_tokens":1,"completion_tokens":2}}),
            &mut response,
            &mut |event| events.push(event),
        );
        assert_eq!(response.content, "ab");
        assert_eq!(response.usage.completion_tokens, 2);
        assert!(
            events
                .iter()
                .any(|event| matches!(event, StreamEvent::TextDelta(v) if v == "b"))
        );
    }

    #[test]
    fn aggregates_openai_chat_stream_tool_call_deltas() {
        let mut response = CompletionResponse::default();
        let mut events = Vec::new();
        parse_openai_chat_stream(
            &json!({
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "id": "call_1",
                            "type": "function",
                            "function": {"name": "sql", "arguments": "{\"query\":"}
                        }]
                    }
                }]
            }),
            &mut response,
            &mut |event| events.push(event),
        );
        parse_openai_chat_stream(
            &json!({
                "choices": [{
                    "delta": {
                        "tool_calls": [{
                            "index": 0,
                            "function": {"arguments": "\"select 1\"}"}
                        }]
                    }
                }]
            }),
            &mut response,
            &mut |event| events.push(event),
        );
        assert_eq!(response.tool_calls.len(), 1);
        assert_eq!(response.tool_calls[0].id, "call_1");
        assert_eq!(response.tool_calls[0].name, "sql");
        assert_eq!(
            response.tool_calls[0].arguments,
            Value::String("{\"query\":\"select 1\"}".to_string())
        );

        finalize_stream_tool_calls(&mut response);
        assert_eq!(
            response.tool_calls[0].arguments,
            json!({"query": "select 1"})
        );
        assert!(
            events
                .iter()
                .any(|event| matches!(event, StreamEvent::ToolCallDelta { index: 0, .. }))
        );
    }

    async fn mock_http_server(
        response_body: &'static str,
    ) -> (String, tokio::task::JoinHandle<(String, String)>) {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut request = Vec::new();
            let mut buffer = [0u8; 4096];
            let (header_end, content_length) = loop {
                let read = socket.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break (request.len(), 0);
                }
                request.extend_from_slice(&buffer[..read]);
                if let Some(header_end) =
                    request.windows(4).position(|window| window == b"\r\n\r\n")
                {
                    let end = header_end + 4;
                    let headers = String::from_utf8_lossy(&request[..end]).to_ascii_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    break (end, length);
                }
            };
            while request.len() < header_end + content_length {
                let read = socket.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&buffer[..read]);
            }
            let text = String::from_utf8_lossy(&request).to_string();
            let path = text.lines().next().unwrap_or_default().to_string();
            let body = text
                .split_once("\r\n\r\n")
                .map(|(_, body)| body.to_string())
                .unwrap_or_default();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                response_body.len(),
                response_body
            );
            socket.write_all(response.as_bytes()).await.unwrap();
            (path, body)
        });
        (format!("http://{address}"), handle)
    }

    #[tokio::test]
    async fn four_protocols_hit_expected_endpoints_and_parse_responses() {
        let cases = [
            (
                Protocol::OpenAiChat,
                "/v1/chat/completions",
                r#"{"choices":[{"message":{"content":"openai-chat"}}]}"#,
            ),
            (
                Protocol::OpenAiResponses,
                "/v1/responses",
                r#"{"output":[{"type":"message","content":[{"type":"output_text","text":"openai-responses"}]}]}"#,
            ),
            (
                Protocol::AnthropicMessages,
                "/v1/messages",
                r#"{"content":[{"type":"text","text":"anthropic"}]}"#,
            ),
            (
                Protocol::GeminiNative,
                ":generateContent",
                r#"{"candidates":[{"content":{"parts":[{"text":"gemini"}]}}]}"#,
            ),
        ];
        for (protocol, expected_path, response) in cases {
            let (base, server) = mock_http_server(response).await;
            let client = AiClient::new(&base, "test-key", protocol).unwrap();
            let result = client
                .complete(CompletionRequest::new(
                    "test-model",
                    vec![Message::user("hello")],
                ))
                .await
                .unwrap();
            let (path, body) = server.await.unwrap();
            assert!(path.contains(expected_path), "{protocol:?}: {path}");
            let body: Value = serde_json::from_str(&body).unwrap();
            assert!(body.is_object(), "{protocol:?} request body");
            assert!(!result.content.is_empty(), "{protocol:?} response");
        }
    }

    #[test]
    fn openai_responses_accepts_function_call_without_text() {
        let parsed = parse_openai_responses_response(&json!({
            "output": [{
                "type": "function_call",
                "call_id": "call_resp_1",
                "name": "search_messages",
                "arguments": "{\"keyword\":\"课件\"}"
            }]
        }))
        .unwrap();
        assert!(parsed.content.is_empty());
        assert_eq!(parsed.tool_calls.len(), 1);
        assert_eq!(parsed.tool_calls[0].id, "call_resp_1");
        assert_eq!(parsed.tool_calls[0].name, "search_messages");
        assert_eq!(parsed.tool_calls[0].arguments, json!({"keyword": "课件"}));
    }

    #[tokio::test]
    async fn four_protocols_stream_tool_calls_and_reasoning_end_to_end() {
        async fn sse_server(chunks: Vec<Vec<u8>>) -> String {
            let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
            let addr = listener.local_addr().unwrap();
            tokio::spawn(async move {
                let (mut socket, _) = listener.accept().await.unwrap();
                let mut req = [0u8; 4096];
                let _ = socket.read(&mut req).await;
                let header = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nConnection: close\r\n\r\n";
                socket.write_all(header.as_bytes()).await.unwrap();
                for chunk in chunks {
                    socket.write_all(&chunk).await.unwrap();
                    socket.flush().await.unwrap();
                }
            });
            format!("http://{addr}")
        }

        // 1. OpenAI Chat SSE with multi-byte UTF-8 split across TCP chunks + reasoning + tool call
        let raw_utf8_event = b"data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"\xe6\x80\x9d\xe8\x80\x83\",\"content\":\"\xe5\xa2\xa8\xe6\xba\xaf\xe6\xa1\xa3\xe6\xa1\x88\"}}]}\n\n".to_vec();
        // Deliberately slice right in the middle of the 3-byte UTF-8 char '墨' (0xE5 0xA2 0xA8)
        let split_at = raw_utf8_event
            .windows(3)
            .position(|w| w == "墨".as_bytes())
            .unwrap()
            + 1;
        let base_oai = sse_server(vec![
            raw_utf8_event[..split_at].to_vec(),
            raw_utf8_event[split_at..].to_vec(),
            b"data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c1\",\"function\":{\"name\":\"list_attachments\",\"arguments\":\"{\\\"limit\\\":5}\"}}]}}]}\n\ndata: [DONE]\n\n".to_vec(),
        ])
        .await;
        let client = AiClient::new(&base_oai, "k", Protocol::OpenAiChat).unwrap();
        let mut saw_reasoning = String::new();
        let resp = client
            .stream(
                CompletionRequest::new("m", vec![Message::user("hi")]),
                |ev| {
                    if let StreamEvent::ReasoningDelta(d) = ev {
                        saw_reasoning.push_str(&d);
                    }
                },
            )
            .await
            .unwrap();
        assert_eq!(resp.content, "墨溯档案");
        assert!(!resp.content.contains('\u{FFFD}'));
        assert_eq!(saw_reasoning, "思考");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].name, "list_attachments");
        assert_eq!(resp.tool_calls[0].arguments, json!({"limit": 5}));

        // 2. OpenAI Responses SSE keeps Object arguments intact after finalize_stream_tool_calls
        let base_resp = sse_server(vec![
            b"data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"plan\"}\n\n".to_vec(),
            b"data: {\"type\":\"response.output_text.delta\",\"delta\":\"done\"}\n\n".to_vec(),
            b"data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"fc_1\",\"name\":\"chat_stats\",\"arguments\":\"{\\\"limit\\\":10}\"}}\n\n".to_vec(),
        ])
        .await;
        let client = AiClient::new(&base_resp, "k", Protocol::OpenAiResponses).unwrap();
        let resp = client
            .stream(
                CompletionRequest::new("m", vec![Message::user("hi")]),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(resp.reasoning, "plan");
        assert_eq!(resp.content, "done");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "fc_1");
        assert_eq!(resp.tool_calls[0].arguments, json!({"limit": 10}));

        // 3. Anthropic Messages SSE tool_use + thinking + partial input_json_delta
        let base_ant = sse_server(vec![
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"ant-think\"}}\n\n".to_vec(),
            b"event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_1\",\"name\":\"search_messages\",\"input\":{}}}\n\n".to_vec(),
            b"event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"keyword\\\":\"}}\n\n".to_vec(),
            "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"\\\"预算\\\"}\"}}\n\n".as_bytes().to_vec(),
        ])
        .await;
        let client = AiClient::new(&base_ant, "k", Protocol::AnthropicMessages).unwrap();
        let resp = client
            .stream(
                CompletionRequest::new("m", vec![Message::user("hi")]),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(resp.reasoning, "ant-think");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].id, "toolu_1");
        assert_eq!(resp.tool_calls[0].name, "search_messages");
        assert_eq!(resp.tool_calls[0].arguments, json!({"keyword": "预算"}));

        // 4. Gemini Native SSE thought + functionCall + text
        let base_gem = sse_server(vec![
            b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"gem-think\"},{\"functionCall\":{\"name\":\"list_attachments\",\"args\":{\"category\":\"file\"}}}]}}]}\n\n".to_vec(),
            b"data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"gem-ok\"}]}}]}\n\n".to_vec(),
        ])
        .await;
        let client = AiClient::new(&base_gem, "k", Protocol::GeminiNative).unwrap();
        let resp = client
            .stream(
                CompletionRequest::new("m", vec![Message::user("hi")]),
                |_| {},
            )
            .await
            .unwrap();
        assert_eq!(resp.reasoning, "gem-think");
        assert_eq!(resp.content, "gem-ok");
        assert_eq!(resp.tool_calls.len(), 1);
        assert_eq!(resp.tool_calls[0].name, "list_attachments");
        assert_eq!(resp.tool_calls[0].arguments, json!({"category": "file"}));
    }

    #[tokio::test]
    async fn api_key_is_redacted_from_transport_and_status_errors() {
        let secret = "sk-canary-never-leak-778899";
        // Unreachable port with Gemini Native (puts key in URL query string)
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let dead_addr = listener.local_addr().unwrap();
        drop(listener);
        let client = AiClient::new(
            format!("http://{dead_addr}"),
            secret,
            Protocol::GeminiNative,
        )
        .unwrap();
        let err = client
            .complete(CompletionRequest::new(
                "gemini-2.5",
                vec![Message::user("hi")],
            ))
            .await
            .unwrap_err()
            .to_string();
        assert!(!err.contains(secret), "transport error leaked key: {err}");

        // HTTP 401 echoing key in response body
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 2048];
            let _ = socket.read(&mut buf).await;
            let body = format!("{{\"error\":\"invalid key {secret}\"}}");
            let resp = format!(
                "HTTP/1.1 401 Unauthorized\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                body.len(),
                body
            );
            socket.write_all(resp.as_bytes()).await.unwrap();
        });
        let client = AiClient::new(format!("http://{addr}"), secret, Protocol::OpenAiChat).unwrap();
        let err = client
            .complete(CompletionRequest::new("gpt-4o", vec![Message::user("hi")]))
            .await
            .unwrap_err()
            .to_string();
        assert!(!err.contains(secret), "status error leaked key: {err}");
        assert!(err.contains("[REDACTED]"));
    }
}
