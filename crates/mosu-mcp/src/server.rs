//! Stdio JSON-RPC 2.0 MCP server backed by [`mosu_agent::AgentToolBox`].

use std::io::{self, BufRead, Write};
use std::path::Path;

use mosu_agent::AgentToolBox;
use mosu_model::{MosuError, Result};
use serde_json::{Value, json};

use crate::protocol::{
    INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, JSONRPC_VERSION, MCP_PROTOCOL_VERSION,
    METHOD_NOT_FOUND, McpToolCallResult, McpToolDef, PARSE_ERROR, SERVER_NAME, SERVER_VERSION,
    JsonRpcRequest, JsonRpcResponse,
};

/// Ordered list of read-only tools exposed over MCP.
pub const EXPOSED_TOOLS: &[&str] = &[
    "describe_schema",
    "execute_readonly_sql",
    "search_messages",
    "list_sessions",
    "chat_stats",
    "user_profile",
    "contact_profile",
    "db_health_check",
];

/// Model Context Protocol (MCP) stdio JSON-RPC 2.0 server.
///
/// Wraps [`AgentToolBox`] so external AI clients (Claude Code, Cursor, etc.) can safely query
/// unified cross-platform IM databases through the hardware-enforced read-only SQLite sandbox.
pub struct McpServer {
    toolbox: AgentToolBox,
}

impl McpServer {
    /// Creates a new MCP server backed by an existing [`AgentToolBox`].
    #[must_use]
    pub fn new(toolbox: AgentToolBox) -> Self {
        Self { toolbox }
    }

    /// Opens a unified SQLite database in strict read-only mode and wraps it in an [`McpServer`].
    pub fn open(db_path: impl AsRef<Path>) -> Result<Self> {
        let toolbox = AgentToolBox::open(db_path)?;
        Ok(Self::new(toolbox))
    }

    /// Returns a reference to the underlying read-only [`AgentToolBox`].
    #[must_use]
    pub fn toolbox(&self) -> &AgentToolBox {
        &self.toolbox
    }

    /// Returns the MCP tool definitions exposed by this server.
    #[must_use]
    pub fn tool_definitions() -> Vec<McpToolDef> {
        let all_defs = AgentToolBox::tool_definitions();
        let mut exposed = Vec::with_capacity(EXPOSED_TOOLS.len());
        for &tool_name in EXPOSED_TOOLS {
            if let Some(def) = all_defs.iter().find(|d| d.name == tool_name) {
                exposed.push(McpToolDef {
                    name: def.name.clone(),
                    description: def.description.clone(),
                    input_schema: def.parameters.clone(),
                });
            }
        }
        exposed
    }

    /// Processes a single newline-delimited JSON-RPC 2.0 line.
    ///
    /// Returns `None` for blank lines and notification messages (`notifications/*` or requests
    /// without an `id`). Returns `Some(json)` for responses and protocol errors.
    #[must_use]
    pub fn handle_line(&self, line: &str) -> Option<String> {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            return None;
        }

        let raw: Value = match serde_json::from_str(trimmed) {
            Ok(v) => v,
            Err(err) => {
                let resp = JsonRpcResponse::err(
                    Value::Null,
                    PARSE_ERROR,
                    format!("invalid JSON payload: {err}"),
                );
                return Some(serialize_response(&resp));
            }
        };

        let Some(obj) = raw.as_object() else {
            let resp = JsonRpcResponse::err(
                Value::Null,
                INVALID_REQUEST,
                "JSON-RPC request must be a JSON object",
            );
            return Some(serialize_response(&resp));
        };

        let fallback_id = obj.get("id").cloned().unwrap_or(Value::Null);

        let req: JsonRpcRequest = match serde_json::from_value(raw) {
            Ok(req) => req,
            Err(err) => {
                let resp = JsonRpcResponse::err(
                    fallback_id,
                    INVALID_REQUEST,
                    format!("invalid JSON-RPC request: {err}"),
                );
                return Some(serialize_response(&resp));
            }
        };

        if req.jsonrpc != JSONRPC_VERSION {
            let resp = JsonRpcResponse::err(
                req.id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                format!("unsupported jsonrpc version: `{}`", req.jsonrpc),
            );
            return Some(serialize_response(&resp));
        }

        if req.method.trim().is_empty() {
            let resp = JsonRpcResponse::err(
                req.id.unwrap_or(Value::Null),
                INVALID_REQUEST,
                "JSON-RPC `method` must not be empty",
            );
            return Some(serialize_response(&resp));
        }

        self.handle_request(&req).map(|resp| serialize_response(&resp))
    }

    /// Dispatches a parsed [`JsonRpcRequest`] and returns an optional [`JsonRpcResponse`].
    #[must_use]
    pub fn handle_request(&self, req: &JsonRpcRequest) -> Option<JsonRpcResponse> {
        if req.method == "notifications/initialized" || req.method.starts_with("notifications/") {
            return None;
        }

        let id = req.id.clone()?;

        let resp = match req.method.as_str() {
            "initialize" => JsonRpcResponse::ok(
                id,
                json!({
                    "protocolVersion": MCP_PROTOCOL_VERSION,
                    "capabilities": {
                        "tools": { "listChanged": false }
                    },
                    "serverInfo": {
                        "name": SERVER_NAME,
                        "version": SERVER_VERSION
                    },
                    "instructions": "墨溯 mosu 只读 MCP 服务：所有数据库访问均受底层 SQLite 只读 Authorizer 保护，严禁写入。可先调用 describe_schema / list_sessions / chat_stats 了解数据结构，再通过 execute_readonly_sql 或 search_messages 取证。"
                }),
            ),
            "ping" => JsonRpcResponse::ok(id, json!({})),
            "tools/list" => JsonRpcResponse::ok(
                id,
                json!({
                    "tools": Self::tool_definitions()
                }),
            ),
            "resources/list" => JsonRpcResponse::ok(id, json!({ "resources": [] })),
            "resources/templates/list" => {
                JsonRpcResponse::ok(id, json!({ "resourceTemplates": [] }))
            }
            "prompts/list" => JsonRpcResponse::ok(id, json!({ "prompts": [] })),
            "tools/call" => self.handle_tools_call(id, req.params.as_ref()),
            unknown => JsonRpcResponse::err(
                id,
                METHOD_NOT_FOUND,
                format!("method not found: {unknown}"),
            ),
        };

        Some(resp)
    }

    /// Runs the blocking newline-delimited JSON-RPC 2.0 stdio loop until EOF.
    ///
    /// Only JSON-RPC responses are written to `writer`; never emit logs to stdout.
    pub fn serve_stdio(&self, mut reader: impl BufRead, mut writer: impl Write) -> io::Result<()> {
        let mut line = String::new();
        loop {
            line.clear();
            let bytes = reader.read_line(&mut line)?;
            if bytes == 0 {
                break;
            }
            if let Some(response) = self.handle_line(&line) {
                writeln!(writer, "{response}")?;
                writer.flush()?;
            }
        }
        Ok(())
    }

    fn handle_tools_call(&self, id: Value, params: Option<&Value>) -> JsonRpcResponse {
        let Some(params_obj) = params.and_then(Value::as_object) else {
            return JsonRpcResponse::err(
                id,
                INVALID_PARAMS,
                "tools/call requires a JSON object `params`",
            );
        };

        let Some(tool_name) = params_obj
            .get("name")
            .and_then(Value::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
        else {
            return JsonRpcResponse::err(
                id,
                INVALID_PARAMS,
                "tools/call missing required string parameter `name`",
            );
        };

        if !EXPOSED_TOOLS.contains(&tool_name) {
            return JsonRpcResponse::err(
                id,
                INVALID_PARAMS,
                format!("unknown or unexposed tool: {tool_name}"),
            );
        }

        let arguments = match params_obj.get("arguments") {
            None | Some(Value::Null) => json!({}),
            Some(v @ Value::Object(_)) => v.clone(),
            Some(_) => {
                return JsonRpcResponse::err(
                    id,
                    INVALID_PARAMS,
                    "tools/call parameter `arguments` must be a JSON object",
                );
            }
        };

        if let Err(msg) = validate_required_arguments(tool_name, &arguments) {
            return JsonRpcResponse::err(id, INVALID_PARAMS, msg);
        }

        match self.toolbox.execute_tool(tool_name, &arguments) {
            Ok(evidence) => match serde_json::to_value(&evidence) {
                Ok(payload) => {
                    let result = McpToolCallResult::success(payload);
                    match serde_json::to_value(result) {
                        Ok(val) => JsonRpcResponse::ok(id, val),
                        Err(err) => JsonRpcResponse::err(
                            id,
                            INTERNAL_ERROR,
                            format!("failed to encode tool result: {err}"),
                        ),
                    }
                }
                Err(err) => JsonRpcResponse::err(
                    id,
                    INTERNAL_ERROR,
                    format!("failed to serialize evidence payload: {err}"),
                ),
            },
            Err(MosuError::InvalidArgument(msg) | MosuError::Unsupported(msg)) => {
                JsonRpcResponse::err(id, INVALID_PARAMS, msg)
            }
            Err(err) => {
                let result = McpToolCallResult::tool_error(err.to_string());
                match serde_json::to_value(result) {
                    Ok(val) => JsonRpcResponse::ok(id, val),
                    Err(ser_err) => JsonRpcResponse::err(
                        id,
                        INTERNAL_ERROR,
                        format!("failed to encode tool error: {ser_err}"),
                    ),
                }
            }
        }
    }
}

fn validate_required_arguments(tool_name: &str, args: &Value) -> std::result::Result<(), String> {
    match tool_name {
        "execute_readonly_sql" => {
            let valid = args
                .get("sql")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !valid {
                return Err("missing required string parameter `sql`".to_string());
            }
        }
        "contact_profile" => {
            let valid = args
                .get("session_id")
                .and_then(Value::as_str)
                .is_some_and(|s| !s.trim().is_empty());
            if !valid {
                return Err("missing required string parameter `session_id`".to_string());
            }
        }
        _ => {}
    }
    Ok(())
}

fn serialize_response(resp: &JsonRpcResponse) -> String {
    serde_json::to_string(resp).unwrap_or_else(|err| {
        format!(
            r#"{{"jsonrpc":"2.0","id":null,"error":{{"code":{INTERNAL_ERROR},"message":"serialization error: {err}"}}}}"#
        )
    })
}
