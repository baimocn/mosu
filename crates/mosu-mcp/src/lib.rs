//! Model Context Protocol (MCP) stdio JSON-RPC 2.0 server for `mosu`.
//!
//! Exposes `mosu-index` (hardware-enforced read-only SQL sandbox), `mosu-analytics`,
//! and `mosu-agent` (`AgentToolBox`) to external AI clients over newline-delimited
//! JSON-RPC 2.0 on stdin/stdout.

pub mod protocol;
pub mod server;

pub const CRATE_NAME: &str = "mosu-mcp";

pub use protocol::{
    INTERNAL_ERROR, INVALID_PARAMS, INVALID_REQUEST, JSONRPC_VERSION, JsonRpcError, JsonRpcRequest,
    JsonRpcResponse, MCP_PROTOCOL_VERSION, METHOD_NOT_FOUND, McpContentBlock, McpToolCallResult,
    McpToolDef, PARSE_ERROR, SERVER_NAME, SERVER_VERSION,
};
pub use server::{EXPOSED_TOOLS, McpServer};

#[cfg(test)]
mod tests {
    use std::io::Cursor;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    use mosu_index::IndexStore;
    use mosu_model::{
        ChatDataSource, Contact, MediaRef, Message, MessageKind, MessageQuery, ResolvedMedia,
        Result, Session, SessionKind, SourceKind,
    };
    use serde_json::{Value, json};

    use super::*;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempWorkDir(PathBuf);

    impl TempWorkDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("mosu_mcp_test_{tag}_{pid}_{seq}"));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn db_path(&self) -> PathBuf {
            self.0.join("unified.db")
        }
    }

    impl Drop for TempWorkDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    struct MockSource {
        kind: SourceKind,
        contacts: Vec<Contact>,
        sessions: Vec<Session>,
        messages: Vec<Message>,
    }

    impl ChatDataSource for MockSource {
        fn source_kind(&self) -> SourceKind {
            self.kind
        }

        fn list_sessions(&self) -> Result<Vec<Session>> {
            Ok(self.sessions.clone())
        }

        fn list_contacts(&self) -> Result<Vec<Contact>> {
            Ok(self.contacts.clone())
        }

        fn query_messages(&self, query: &MessageQuery) -> Result<Vec<Message>> {
            Ok(self
                .messages
                .iter()
                .filter(|m| query.source.is_none_or(|s| m.source == s))
                .filter(|m| {
                    query
                        .session_id
                        .as_deref()
                        .is_none_or(|s| m.session_id == s)
                })
                .skip(query.offset)
                .take(query.limit)
                .cloned()
                .collect())
        }

        fn resolve_media(&self, media: &MediaRef) -> Result<ResolvedMedia> {
            Ok(ResolvedMedia {
                kind: media.kind,
                local_path: media.local_path.clone(),
                mime_type: None,
                bytes: Vec::new(),
            })
        }
    }

    fn seed_cross_platform_db(db_path: &Path) {
        let mut store = IndexStore::open(db_path).expect("open IndexStore");

        let wechat = MockSource {
            kind: SourceKind::WeChat,
            contacts: vec![Contact {
                id: "wxid_alice".to_string(),
                source: SourceKind::WeChat,
                nickname: "Alice".to_string(),
                remark: Some("爱丽丝".to_string()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "wxid_alice".to_string(),
                source: SourceKind::WeChat,
                kind: SessionKind::Direct,
                title: "爱丽丝".to_string(),
                last_message_ts_ms: Some(1_770_736_500_000),
                last_message_preview: Some("周末去喝咖啡聊 Rust".to_string()),
                message_count: 3,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                Message {
                    id: "wx_1".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_768_440_600_000,
                    is_self: false,
                    sender_id: "wxid_alice".to_string(),
                    sender_name: "爱丽丝".to_string(),
                    content: "今天一起研究 Rust MCP 协议和 SQLite 只读沙箱吧".to_string(),
                    media: None,
                    raw_type: 1,
                },
                Message {
                    id: "wx_2".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_768_440_720_000,
                    is_self: true,
                    sender_id: "wxid_me".to_string(),
                    sender_name: "我".to_string(),
                    content: "好呀，周末去喝咖啡聊 Rust 性能调优".to_string(),
                    media: None,
                    raw_type: 1,
                },
                Message {
                    id: "wx_3".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_770_736_500_000,
                    is_self: false,
                    sender_id: "wxid_alice".to_string(),
                    sender_name: "爱丽丝".to_string(),
                    content: "这次咖啡厅讨论太棒了，下次继续".to_string(),
                    media: None,
                    raw_type: 1,
                },
            ],
        };

        let qq = MockSource {
            kind: SourceKind::QqNt,
            contacts: vec![Contact {
                id: "qq_bob".to_string(),
                source: SourceKind::QqNt,
                nickname: "Bob".to_string(),
                remark: Some("鲍勃".to_string()),
                alias: None,
                avatar: None,
                is_group: false,
            }],
            sessions: vec![Session {
                id: "group_rust".to_string(),
                source: SourceKind::QqNt,
                kind: SessionKind::Group,
                title: "Rust 交流群".to_string(),
                last_message_ts_ms: Some(1_770_744_000_000),
                last_message_preview: Some("SQLite 只读沙箱通过验收".to_string()),
                message_count: 2,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            messages: vec![
                Message {
                    id: "qq_1".to_string(),
                    session_id: "group_rust".to_string(),
                    source: SourceKind::QqNt,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_770_743_400_000,
                    is_self: false,
                    sender_id: "qq_bob".to_string(),
                    sender_name: "鲍勃".to_string(),
                    content: "深夜排查 SQLite 只读沙箱性能".to_string(),
                    media: None,
                    raw_type: 1,
                },
                Message {
                    id: "qq_2".to_string(),
                    session_id: "group_rust".to_string(),
                    source: SourceKind::QqNt,
                    kind: MessageKind::Text,
                    timestamp_ms: 1_770_744_000_000,
                    is_self: true,
                    sender_id: "qq_me".to_string(),
                    sender_name: "我".to_string(),
                    content: "SQLite 只读沙箱通过验收，零写入非常稳".to_string(),
                    media: None,
                    raw_type: 1,
                },
            ],
        };

        store.ingest_source(&wechat).expect("ingest wechat");
        store.ingest_source(&qq).expect("ingest qq");
    }

    fn run_stdio_lines(server: &McpServer, requests: &[String]) -> Vec<Value> {
        let input = format!("{}\n", requests.join("\n"));
        let reader = Cursor::new(input.into_bytes());
        let mut output = Vec::new();
        server
            .serve_stdio(reader, &mut output)
            .expect("serve_stdio should succeed");
        let out_str = String::from_utf8(output).expect("valid utf8 output");
        out_str
            .lines()
            .map(|line| serde_json::from_str::<Value>(line).expect("valid json response line"))
            .collect()
    }

    #[test]
    fn test_full_stdio_pipeline_initialize_list_and_readonly_tools() {
        let tmp = TempWorkDir::new("stdio_pipeline");
        seed_cross_platform_db(&tmp.db_path());
        let server = McpServer::open(tmp.db_path()).expect("open McpServer");

        let requests = vec![
            json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "initialize",
                "params": {
                    "protocolVersion": "2025-06-18",
                    "clientInfo": { "name": "test-client", "version": "1.0" }
                }
            })
            .to_string(),
            // Notification must produce NO output line
            json!({
                "jsonrpc": "2.0",
                "method": "notifications/initialized",
                "params": {}
            })
            .to_string(),
            // Blank line must produce NO output line
            "   ".to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": 2,
                "method": "ping"
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": 3,
                "method": "tools/list",
                "params": {}
            })
            .to_string(),
            // Cross-platform readonly SQL aggregation
            json!({
                "jsonrpc": "2.0",
                "id": 4,
                "method": "tools/call",
                "params": {
                    "name": "execute_readonly_sql",
                    "arguments": {
                        "sql": "SELECT source, COUNT(*) AS cnt FROM unified_messages GROUP BY source ORDER BY source",
                        "max_rows": 50
                    }
                }
            })
            .to_string(),
            // Mutating DELETE must be blocked by SQLite Authorizer
            json!({
                "jsonrpc": "2.0",
                "id": 5,
                "method": "tools/call",
                "params": {
                    "name": "execute_readonly_sql",
                    "arguments": {
                        "sql": "DELETE FROM unified_messages"
                    }
                }
            })
            .to_string(),
            // Verify search_messages returns verbatim hits
            json!({
                "jsonrpc": "2.0",
                "id": 6,
                "method": "tools/call",
                "params": {
                    "name": "search_messages",
                    "arguments": {
                        "keyword": "咖啡",
                        "limit": 10
                    }
                }
            })
            .to_string(),
            // Verify chat_stats confirms all 5 messages remain intact after blocked DELETE
            json!({
                "jsonrpc": "2.0",
                "id": 7,
                "method": "tools/call",
                "params": {
                    "name": "chat_stats",
                    "arguments": {}
                }
            })
            .to_string(),
        ];

        let responses = run_stdio_lines(&server, &requests);
        // 7 requests with ids; 1 notification + 1 blank line skipped
        assert_eq!(responses.len(), 7);

        // 1. initialize
        assert_eq!(responses[0]["id"], 1);
        assert_eq!(
            responses[0]["result"]["protocolVersion"],
            MCP_PROTOCOL_VERSION
        );
        assert_eq!(responses[0]["result"]["serverInfo"]["name"], SERVER_NAME);

        // 2. ping
        assert_eq!(responses[1]["id"], 2);
        assert_eq!(responses[1]["result"], json!({}));

        // 3. tools/list
        assert_eq!(responses[2]["id"], 3);
        let tools = responses[2]["result"]["tools"]
            .as_array()
            .expect("tools array");
        let tool_names: Vec<&str> = tools
            .iter()
            .map(|t| t["name"].as_str().expect("tool name"))
            .collect();
        assert_eq!(tool_names, EXPOSED_TOOLS);
        assert!(!tool_names.contains(&"delegate_tasks"));
        for tool in tools {
            assert!(tool.get("inputSchema").is_some(), "missing inputSchema");
        }

        // 4. execute_readonly_sql (cross-platform SELECT)
        assert_eq!(responses[3]["id"], 4);
        assert_eq!(responses[3]["result"]["isError"], false);
        let sql_data = &responses[3]["result"]["structuredContent"]["data"];
        assert_eq!(sql_data["row_count"], 2);
        let rows = sql_data["rows"].as_array().expect("sql rows");
        assert_eq!(rows[0], json!(["qqnt", 2]));
        assert_eq!(rows[1], json!(["wechat", 3]));

        // 5. execute_readonly_sql (DELETE blocked)
        assert_eq!(responses[4]["id"], 5);
        assert_eq!(responses[4]["result"]["isError"], true);
        let err_text = responses[4]["result"]["content"][0]["text"]
            .as_str()
            .expect("error text");
        assert!(!err_text.is_empty());

        // 6. search_messages
        assert_eq!(responses[5]["id"], 6);
        assert_eq!(responses[5]["result"]["isError"], false);
        let search_ev = &responses[5]["result"]["structuredContent"];
        assert_eq!(search_ev["source"], "verbatim");
        assert_eq!(search_ev["verbatim_quotes"].as_array().unwrap().len(), 2);

        // 7. chat_stats (database intact -> still 5 messages)
        assert_eq!(responses[6]["id"], 7);
        assert_eq!(responses[6]["result"]["isError"], false);
        let overview = &responses[6]["result"]["structuredContent"]["data"]["overview"];
        assert_eq!(overview["total_messages"], 5);
        assert_eq!(overview["my_messages"], 2);
    }

    #[test]
    fn test_all_remaining_readonly_tools_and_probe_methods() {
        let tmp = TempWorkDir::new("all_tools");
        seed_cross_platform_db(&tmp.db_path());
        let server = McpServer::open(tmp.db_path()).expect("open McpServer");

        let requests = vec![
            json!({
                "jsonrpc": "2.0",
                "id": "schema",
                "method": "tools/call",
                "params": { "name": "describe_schema", "arguments": {} }
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": "sessions",
                "method": "tools/call",
                "params": { "name": "list_sessions", "arguments": { "limit": 10 } }
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": "uprof",
                "method": "tools/call",
                "params": { "name": "user_profile", "arguments": { "limit": 100 } }
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": "cprof",
                "method": "tools/call",
                "params": {
                    "name": "contact_profile",
                    "arguments": { "session_id": "wxid_alice", "limit": 100 }
                }
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": "health",
                "method": "tools/call",
                "params": { "name": "db_health_check" }
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": "res",
                "method": "resources/list"
            })
            .to_string(),
            json!({
                "jsonrpc": "2.0",
                "id": "prompts",
                "method": "prompts/list"
            })
            .to_string(),
        ];

        let responses = run_stdio_lines(&server, &requests);
        assert_eq!(responses.len(), 7);

        // describe_schema
        assert_eq!(responses[0]["result"]["isError"], false);
        let tables = responses[0]["result"]["structuredContent"]["data"]["schema"]["tables"]
            .as_array()
            .expect("tables");
        assert!(tables.iter().any(|t| t["name"] == "unified_messages"));

        // list_sessions
        assert_eq!(responses[1]["result"]["isError"], false);
        assert_eq!(
            responses[1]["result"]["structuredContent"]["data"]
                .as_array()
                .unwrap()
                .len(),
            2
        );

        // user_profile
        assert_eq!(responses[2]["result"]["isError"], false);
        assert_eq!(
            responses[2]["result"]["structuredContent"]["data"]["total_messages"],
            5
        );

        // contact_profile
        assert_eq!(responses[3]["result"]["isError"], false);
        assert_eq!(
            responses[3]["result"]["structuredContent"]["data"]["contact_name"],
            "爱丽丝"
        );

        // db_health_check
        assert_eq!(responses[4]["result"]["isError"], false);
        assert_eq!(
            responses[4]["result"]["structuredContent"]["data"]["healthy"],
            true
        );
        assert_eq!(
            responses[4]["result"]["structuredContent"]["data"]["messages_count"],
            5
        );

        // resources/list & prompts/list
        assert_eq!(responses[5]["result"]["resources"], json!([]));
        assert_eq!(responses[6]["result"]["prompts"], json!([]));
    }

    #[test]
    fn test_error_codes_malformed_json_unknown_method_and_missing_params() {
        let tmp = TempWorkDir::new("errors");
        seed_cross_platform_db(&tmp.db_path());
        let server = McpServer::open(tmp.db_path()).expect("open McpServer");

        // 1. Malformed JSON -> -32700 Parse Error
        let bad_json_resp: Value = serde_json::from_str(
            &server
                .handle_line("{not valid json")
                .expect("parse error response"),
        )
        .unwrap();
        assert_eq!(bad_json_resp["error"]["code"], PARSE_ERROR);
        assert_eq!(bad_json_resp["id"], Value::Null);

        // 2. Non-object JSON or wrong jsonrpc version -> -32600 Invalid Request
        let non_obj_resp: Value = serde_json::from_str(
            &server
                .handle_line("[1, 2, 3]")
                .expect("invalid request response"),
        )
        .unwrap();
        assert_eq!(non_obj_resp["error"]["code"], INVALID_REQUEST);

        let wrong_ver_resp: Value = serde_json::from_str(
            &server
                .handle_line(r#"{"jsonrpc":"1.0","id":10,"method":"ping"}"#)
                .expect("wrong version response"),
        )
        .unwrap();
        assert_eq!(wrong_ver_resp["error"]["code"], INVALID_REQUEST);
        assert_eq!(wrong_ver_resp["id"], 10);

        // 3. Unknown method with id -> -32601 Method Not Found
        let unknown_method_resp: Value = serde_json::from_str(
            &server
                .handle_line(r#"{"jsonrpc":"2.0","id":11,"method":"does/not_exist"}"#)
                .expect("method not found response"),
        )
        .unwrap();
        assert_eq!(unknown_method_resp["error"]["code"], METHOD_NOT_FOUND);
        assert_eq!(unknown_method_resp["id"], 11);

        // Notification with unknown method (no id) -> None
        assert!(
            server
                .handle_line(r#"{"jsonrpc":"2.0","method":"does/not_exist"}"#)
                .is_none()
        );
        assert!(
            server
                .handle_line(r#"{"jsonrpc":"2.0","method":"notifications/cancelled"}"#)
                .is_none()
        );

        // 4. Missing / invalid params in tools/call -> -32602 Invalid Params
        let invalid_param_cases = [
            // missing params entirely
            json!({ "jsonrpc": "2.0", "id": 20, "method": "tools/call" }),
            // missing tool name
            json!({ "jsonrpc": "2.0", "id": 21, "method": "tools/call", "params": { "arguments": {} } }),
            // unknown / unexposed tool (delegate_tasks must not be exposed)
            json!({ "jsonrpc": "2.0", "id": 22, "method": "tools/call", "params": { "name": "delegate_tasks", "arguments": {} } }),
            // arguments is not an object
            json!({ "jsonrpc": "2.0", "id": 23, "method": "tools/call", "params": { "name": "chat_stats", "arguments": "bad" } }),
            // execute_readonly_sql missing required `sql`
            json!({ "jsonrpc": "2.0", "id": 24, "method": "tools/call", "params": { "name": "execute_readonly_sql", "arguments": {} } }),
            // contact_profile missing required `session_id`
            json!({ "jsonrpc": "2.0", "id": 25, "method": "tools/call", "params": { "name": "contact_profile", "arguments": {} } }),
            // invalid source enum passed to list_sessions
            json!({ "jsonrpc": "2.0", "id": 26, "method": "tools/call", "params": { "name": "list_sessions", "arguments": { "source": "telegram" } } }),
        ];

        for case in invalid_param_cases {
            let line = case.to_string();
            let resp: Value = serde_json::from_str(
                &server
                    .handle_line(&line)
                    .expect("expected invalid params response"),
            )
            .unwrap();
            assert_eq!(
                resp["error"]["code"], INVALID_PARAMS,
                "expected -32602 for case: {line}, got: {resp}"
            );
            assert_eq!(resp["id"], case["id"]);
        }
    }
}
