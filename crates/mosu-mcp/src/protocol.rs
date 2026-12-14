//! JSON-RPC 2.0 and Model Context Protocol (MCP) wire types.

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// JSON-RPC 2.0 version literal.
pub const JSONRPC_VERSION: &str = "2.0";

/// Supported MCP protocol version advertised during `initialize`.
pub const MCP_PROTOCOL_VERSION: &str = "2025-06-18";

/// Server name advertised in `initialize.serverInfo`.
pub const SERVER_NAME: &str = "mosu-mcp";

/// Server version advertised in `initialize.serverInfo`.
pub const SERVER_VERSION: &str = env!("CARGO_PKG_VERSION");

/// JSON-RPC 2.0 standard error code: invalid JSON received.
pub const PARSE_ERROR: i32 = -32700;

/// JSON-RPC 2.0 standard error code: JSON is not a valid request object.
pub const INVALID_REQUEST: i32 = -32600;

/// JSON-RPC 2.0 standard error code: method does not exist / is not available.
pub const METHOD_NOT_FOUND: i32 = -32601;

/// JSON-RPC 2.0 standard error code: invalid method parameter(s).
pub const INVALID_PARAMS: i32 = -32602;

/// JSON-RPC 2.0 standard error code: internal JSON-RPC error.
pub const INTERNAL_ERROR: i32 = -32603;

/// JSON-RPC 2.0 request / notification object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcRequest {
    #[serde(default)]
    pub jsonrpc: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub id: Option<Value>,
    pub method: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub params: Option<Value>,
}

impl JsonRpcRequest {
    /// Returns `true` when this message is a JSON-RPC notification (no `id` or `notifications/*`).
    #[must_use]
    pub fn is_notification(&self) -> bool {
        self.id.is_none() || self.method.starts_with("notifications/")
    }
}

/// JSON-RPC 2.0 error object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcError {
    pub code: i32,
    pub message: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// JSON-RPC 2.0 response object.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct JsonRpcResponse {
    pub jsonrpc: String,
    pub id: Value,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub result: Option<Value>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub error: Option<JsonRpcError>,
}

impl JsonRpcResponse {
    /// Builds a successful JSON-RPC 2.0 response.
    #[must_use]
    pub fn ok(id: Value, result: Value) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: Some(result),
            error: None,
        }
    }

    /// Builds an error JSON-RPC 2.0 response.
    #[must_use]
    pub fn err(id: Value, code: i32, message: impl Into<String>) -> Self {
        Self::err_with_data(id, code, message, None)
    }

    /// Builds an error JSON-RPC 2.0 response with optional structured `data`.
    #[must_use]
    pub fn err_with_data(
        id: Value,
        code: i32,
        message: impl Into<String>,
        data: Option<Value>,
    ) -> Self {
        Self {
            jsonrpc: JSONRPC_VERSION.to_string(),
            id,
            result: None,
            error: Some(JsonRpcError {
                code,
                message: message.into(),
                data,
            }),
        }
    }
}

/// MCP tool descriptor returned by `tools/list`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolDef {
    pub name: String,
    pub description: String,
    #[serde(rename = "inputSchema")]
    pub input_schema: Value,
}

/// MCP content block inside `tools/call` results.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpContentBlock {
    #[serde(rename = "type")]
    pub content_type: String,
    pub text: String,
}

impl McpContentBlock {
    /// Creates a plain-text MCP content block.
    #[must_use]
    pub fn text(text: impl Into<String>) -> Self {
        Self {
            content_type: "text".to_string(),
            text: text.into(),
        }
    }
}

/// MCP `tools/call` response payload.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct McpToolCallResult {
    pub content: Vec<McpContentBlock>,
    #[serde(rename = "isError")]
    pub is_error: bool,
    #[serde(
        rename = "structuredContent",
        default,
        skip_serializing_if = "Option::is_none"
    )]
    pub structured_content: Option<Value>,
}

impl McpToolCallResult {
    /// Creates a successful tool call result carrying both JSON text and `structuredContent`.
    #[must_use]
    pub fn success(payload: Value) -> Self {
        let text = serde_json::to_string(&payload).unwrap_or_else(|_| "{}".to_string());
        Self {
            content: vec![McpContentBlock::text(text)],
            is_error: false,
            structured_content: Some(payload),
        }
    }

    /// Creates a tool-execution error result (`isError: true`) so clients / LLMs can inspect why a
    /// tool call was rejected (for example, when the SQLite read-only authorizer blocks writes).
    #[must_use]
    pub fn tool_error(message: impl Into<String>) -> Self {
        Self {
            content: vec![McpContentBlock::text(message)],
            is_error: true,
            structured_content: None,
        }
    }
}
