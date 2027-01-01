//! Deep End-to-End & Adversarial AI Test Suite for Mosu Desktop Core.
//!
//! Exercises every AI pipeline over real local HTTP/SSE mock servers, real SQLite
//! `index.db`, real durable `ai.db`, and real `RunStore` persistence:
//! 1. Model detection across all 4 wire protocols + auth/malformed/redaction edges
//! 2. IM Butler (`stream_agent_ask` / `stream_agent_ask_routed`) across ALL 4 protocols:
//!    ReAct tool calls (`list_attachments` / `search_messages`), Scope hijack defense,
//!    ReasoningDelta + TextDelta streaming, JSON schema contract check vs TS UI,
//!    dual-stage dual-endpoint (`write_base_url`/`write_api_key`), and number audit footnotes
//! 3. Cooperative cancellation, multi-step durable Task checkpoints & resume without
//!    rerunning done steps, plus multi-step `RunStore` evidence persistence
//! 4. Reply suggestions (`suggest_replies_async`) context + formatting + read-only guarantee
//! 5. Offline analytics summary (`summarize_analytics_async`) privacy (zero raw chat leak)
//! 6. Self-clone profile (`build_clone_profile_async`) map-reduce multi-chunk synthesis
//! 7. Digital twin sandbox (`chat_bot_live_async`) across all 4 builtin Personas +
//!    StyleChecker automatic rewrite retries + profile truncation
//! 8. Full-pipeline API Key zero-leakage stress check across all error paths

use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use chrono::{Local, TimeZone};
use mosu_agent::{ApiProtocol, CancellationHandle, RunStatus, RunStore};
use mosu_ai::{AiStore, Scope, TaskStatus, TurnStatus};
use mosu_desktop_core::backend::{
    self, AgentConversationRequest, AgentStreamEvent, SandboxContext,
};
use mosu_index::IndexStore;
use mosu_model::{
    ChatDataSource, Contact, MediaKind, MediaRef, Message, MessageKind, MessageQuery, MosuError,
    ResolvedMedia, Session, SessionKind, SourceKind,
};
use serde_json::{Value, json};
use tempfile::TempDir;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

// ---------------------------------------------------------------------------
// Local Async Mock HTTP/SSE Server
// ---------------------------------------------------------------------------

#[derive(Debug, Clone)]
struct CapturedRequest {
    request_line: String,
    headers_lower: String,
    body: String,
}

#[derive(Debug, Clone)]
enum MockReply {
    Json {
        status: u16,
        body: String,
    },
    Sse {
        events: Vec<String>,
        delay_per_event: Duration,
    },
}

impl MockReply {
    fn ok_json(value: Value) -> Self {
        Self::Json {
            status: 200,
            body: value.to_string(),
        }
    }

    fn err_json(status: u16, body: impl Into<String>) -> Self {
        Self::Json {
            status,
            body: body.into(),
        }
    }

    fn sse(events: Vec<String>) -> Self {
        Self::Sse {
            events,
            delay_per_event: Duration::ZERO,
        }
    }

    fn slow_sse(events: Vec<String>, delay_per_event: Duration) -> Self {
        Self::Sse {
            events,
            delay_per_event,
        }
    }
}

struct MockLlmServer {
    base_url: String,
    captured: Arc<Mutex<Vec<CapturedRequest>>>,
    _handle: tokio::task::JoinHandle<()>,
}

impl MockLlmServer {
    async fn start(replies: Vec<MockReply>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let queue = Arc::new(Mutex::new(VecDeque::from(replies)));
        let captured = Arc::new(Mutex::new(Vec::<CapturedRequest>::new()));
        let captured_clone = captured.clone();

        let handle = tokio::spawn(async move {
            loop {
                let Ok((mut socket, _)) = listener.accept().await else {
                    break;
                };
                let queue = queue.clone();
                let captured = captured_clone.clone();
                tokio::spawn(async move {
                    let mut raw = Vec::new();
                    let mut buf = [0u8; 4096];
                    let (header_end, content_length) = loop {
                        let Ok(n) = socket.read(&mut buf).await else {
                            return;
                        };
                        if n == 0 {
                            break (raw.len(), 0);
                        }
                        raw.extend_from_slice(&buf[..n]);
                        if let Some(pos) = raw.windows(4).position(|w| w == b"\r\n\r\n") {
                            let end = pos + 4;
                            let headers = String::from_utf8_lossy(&raw[..end]).to_ascii_lowercase();
                            let cl = headers
                                .lines()
                                .find_map(|l| l.strip_prefix("content-length:"))
                                .and_then(|v| v.trim().parse::<usize>().ok())
                                .unwrap_or(0);
                            break (end, cl);
                        }
                    };
                    while raw.len() < header_end + content_length {
                        let Ok(n) = socket.read(&mut buf).await else {
                            break;
                        };
                        if n == 0 {
                            break;
                        }
                        raw.extend_from_slice(&buf[..n]);
                    }

                    let head_text = String::from_utf8_lossy(&raw[..header_end]).to_string();
                    let request_line = head_text.lines().next().unwrap_or_default().to_string();
                    let headers_lower = head_text.to_ascii_lowercase();
                    let body = String::from_utf8_lossy(&raw[header_end..]).to_string();

                    captured.lock().unwrap().push(CapturedRequest {
                        request_line,
                        headers_lower,
                        body,
                    });

                    let next = queue.lock().unwrap().pop_front().unwrap_or_else(|| {
                        MockReply::err_json(500, r#"{"error":"mock queue exhausted"}"#)
                    });

                    match next {
                        MockReply::Json { status, body } => {
                            let reason = match status {
                                200 => "OK",
                                401 => "Unauthorized",
                                429 => "Too Many Requests",
                                _ => "Error",
                            };
                            let resp = format!(
                                "HTTP/1.1 {status} {reason}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                                body.len(),
                                body
                            );
                            let _ = socket.write_all(resp.as_bytes()).await;
                        }
                        MockReply::Sse {
                            events,
                            delay_per_event,
                        } => {
                            let head = "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nCache-Control: no-cache\r\nConnection: close\r\n\r\n";
                            if socket.write_all(head.as_bytes()).await.is_err() {
                                return;
                            }
                            for ev in events {
                                if !delay_per_event.is_zero() {
                                    tokio::time::sleep(delay_per_event).await;
                                }
                                if socket.write_all(ev.as_bytes()).await.is_err() {
                                    return;
                                }
                                let _ = socket.flush().await;
                            }
                        }
                    }
                });
            }
        });

        Self {
            base_url: format!("http://{addr}"),
            captured,
            _handle: handle,
        }
    }

    fn requests(&self) -> Vec<CapturedRequest> {
        self.captured.lock().unwrap().clone()
    }
}

// ---------------------------------------------------------------------------
// Synthetic Multi-Session Test Index Fixture
// ---------------------------------------------------------------------------

struct FixtureSource {
    sessions: Vec<Session>,
    contacts: Vec<Contact>,
    messages: Vec<Message>,
}

impl ChatDataSource for FixtureSource {
    fn source_kind(&self) -> SourceKind {
        SourceKind::WeChat
    }
    fn list_sessions(&self) -> mosu_model::Result<Vec<Session>> {
        Ok(self.sessions.clone())
    }
    fn list_contacts(&self) -> mosu_model::Result<Vec<Contact>> {
        Ok(self.contacts.clone())
    }
    fn query_messages(&self, query: &MessageQuery) -> mosu_model::Result<Vec<Message>> {
        let mut out: Vec<Message> = self
            .messages
            .iter()
            .filter(|m| {
                query
                    .session_id
                    .as_deref()
                    .is_none_or(|sid| m.session_id == sid)
            })
            .cloned()
            .collect();
        out.sort_by_key(|m| m.timestamp_ms);
        Ok(out)
    }
    fn resolve_media(&self, _media: &MediaRef) -> mosu_model::Result<ResolvedMedia> {
        Err(MosuError::NotFound("fixture has no media".to_string()))
    }
}

fn ts_ms(year: i32, month: u32, day: u32, hour: u32, min: u32) -> i64 {
    Local
        .with_ymd_and_hms(year, month, day, hour, min, 0)
        .single()
        .unwrap()
        .timestamp_millis()
}

fn build_synthetic_index(dir: &TempDir) -> PathBuf {
    let db_path = dir.path().join("index.db");
    let mut store = IndexStore::open(&db_path).unwrap();

    let src = FixtureSource {
        sessions: vec![
            Session {
                id: "course-group".to_string(),
                source: SourceKind::WeChat,
                kind: SessionKind::Group,
                title: "操作系统课程群".to_string(),
                last_message_ts_ms: Some(ts_ms(2026, 3, 18, 20, 0)),
                last_message_preview: Some("下周三交实验报告".to_string()),
                message_count: 4,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            },
            Session {
                id: "secret-other".to_string(),
                source: SourceKind::WeChat,
                kind: SessionKind::Direct,
                title: "私密财务对话".to_string(),
                last_message_ts_ms: Some(ts_ms(2026, 3, 19, 10, 0)),
                last_message_preview: Some("机密密码 884422".to_string()),
                message_count: 2,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            },
        ],
        contacts: vec![
            Contact {
                id: "teacher".to_string(),
                source: SourceKind::WeChat,
                nickname: "林老师".to_string(),
                remark: Some("林老师".to_string()),
                alias: None,
                avatar: None,
                is_group: false,
            },
            Contact {
                id: "me".to_string(),
                source: SourceKind::WeChat,
                nickname: "我".to_string(),
                remark: None,
                alias: None,
                avatar: None,
                is_group: false,
            },
        ],
        messages: vec![
            Message {
                id: "m1".to_string(),
                session_id: "course-group".to_string(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: ts_ms(2026, 3, 15, 9, 0),
                is_self: false,
                sender_id: "teacher".to_string(),
                sender_name: "林老师".to_string(),
                content: "同学们，本周操作系统实验总分 100 分，截止时间下周三晚 22 点。"
                    .to_string(),
                media: None,
                raw_type: 1,
            },
            Message {
                id: "m2".to_string(),
                session_id: "course-group".to_string(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: ts_ms(2026, 3, 15, 9, 5),
                is_self: false,
                sender_id: "teacher".to_string(),
                sender_name: "林老师".to_string(),
                content: "[文件] OS_Lab3_Guide.pdf".to_string(),
                media: Some(MediaRef {
                    kind: MediaKind::File,
                    md5: Some("abc123def456".to_string()),
                    local_path: Some("OS_Lab3_Guide.pdf".to_string()),
                    size_bytes: Some(204800),
                    ..MediaRef::default()
                }),
                raw_type: 49,
            },
            Message {
                id: "m3".to_string(),
                session_id: "course-group".to_string(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: ts_ms(2026, 3, 18, 19, 30),
                is_self: true,
                sender_id: "me".to_string(),
                sender_name: "我".to_string(),
                content: "行呀 我今晚把内存分页代码写完就发你看看".to_string(),
                media: None,
                raw_type: 1,
            },
            Message {
                id: "m4".to_string(),
                session_id: "course-group".to_string(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: ts_ms(2026, 3, 18, 20, 0),
                is_self: false,
                sender_id: "teacher".to_string(),
                sender_name: "林老师".to_string(),
                content: "好，记得附带测试截图。".to_string(),
                media: None,
                raw_type: 1,
            },
            Message {
                id: "s1".to_string(),
                session_id: "secret-other".to_string(),
                source: SourceKind::WeChat,
                kind: MessageKind::Text,
                timestamp_ms: ts_ms(2026, 3, 19, 10, 0),
                is_self: false,
                sender_id: "cfo".to_string(),
                sender_name: "财务".to_string(),
                content: "SECRET_CHAT_BODY_DO_NOT_UPLOAD_XYZ 银行卡余额 884422 元".to_string(),
                media: None,
                raw_type: 1,
            },
            Message {
                id: "s2".to_string(),
                session_id: "secret-other".to_string(),
                source: SourceKind::WeChat,
                kind: MessageKind::File,
                timestamp_ms: ts_ms(2026, 3, 19, 10, 5),
                is_self: false,
                sender_id: "cfo".to_string(),
                sender_name: "财务".to_string(),
                content: "[文件] Confidential_Salary_2026.xlsx".to_string(),
                media: Some(MediaRef {
                    kind: MediaKind::File,
                    md5: Some("ff00ee11".to_string()),
                    local_path: Some("Confidential_Salary_2026.xlsx".to_string()),
                    size_bytes: Some(40960),
                    ..MediaRef::default()
                }),
                raw_type: 49,
            },
        ],
    };
    store.ingest_source(&src).unwrap();
    db_path
}

// ---------------------------------------------------------------------------
// 1. Model Detection Across All 4 Protocols + Error/Redaction Boundaries
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_01_model_detection_all_four_protocols_and_redaction() {
    let secret = "sk-detect-secret-canary-42";

    // OpenAI Chat & OpenAI Responses
    for proto in [ApiProtocol::OpenAiChat, ApiProtocol::OpenAiResponses] {
        let srv = MockLlmServer::start(vec![MockReply::ok_json(json!({
            "data": [
                {"id": "deepseek-r1"},
                {"id": "claude-sonnet-4"},
                {"id": "gpt-4o-mini"}
            ]
        }))])
        .await;
        let models = backend::detect_models_async(srv.base_url.clone(), secret.to_string(), proto)
            .await
            .unwrap();
        assert_eq!(models.len(), 3);
        let reqs = srv.requests();
        assert!(reqs[0].request_line.contains("GET /v1/models"));
        assert!(
            reqs[0]
                .headers_lower
                .contains(&format!("authorization: bearer {secret}"))
        );
    }

    // Anthropic Messages
    let srv_ant = MockLlmServer::start(vec![MockReply::ok_json(json!({
        "data": [{"id": "claude-3-7-sonnet"}]
    }))])
    .await;
    let models = backend::detect_models_async(
        srv_ant.base_url.clone(),
        secret.to_string(),
        ApiProtocol::AnthropicMessages,
    )
    .await
    .unwrap();
    assert_eq!(models[0].id, "claude-3-7-sonnet");
    let reqs = srv_ant.requests();
    assert!(
        reqs[0]
            .headers_lower
            .contains(&format!("x-api-key: {secret}"))
    );
    assert!(
        reqs[0]
            .headers_lower
            .contains("anthropic-version: 2023-06-01")
    );

    // Gemini Native (strips "models/" prefix and uses ?key=)
    let srv_gem = MockLlmServer::start(vec![MockReply::ok_json(json!({
        "models": [
            {"name": "models/gemini-2.5-flash"},
            {"name": "models/gemini-2.5-pro"}
        ]
    }))])
    .await;
    let models = backend::detect_models_async(
        srv_gem.base_url.clone(),
        secret.to_string(),
        ApiProtocol::GeminiNative,
    )
    .await
    .unwrap();
    assert_eq!(models[0].id, "gemini-2.5-flash");
    assert_eq!(models[1].id, "gemini-2.5-pro");
    assert!(
        srv_gem.requests()[0]
            .request_line
            .contains(&format!("/v1beta/models?key={secret}"))
    );

    // 401 error echoing secret + malformed JSON + empty list + empty URL
    let srv_err = MockLlmServer::start(vec![
        MockReply::err_json(401, format!(r#"{{"error":"bad key {secret}"}}"#)),
        MockReply::Json {
            status: 200,
            body: "not-json".to_string(),
        },
        MockReply::ok_json(json!({"data": []})),
    ])
    .await;
    let err401 = backend::detect_models_async(
        srv_err.base_url.clone(),
        secret.to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap_err();
    assert!(!err401.contains(secret), "401 leaked secret: {err401}");
    assert!(err401.contains("401"));

    let err_bad = backend::detect_models_async(
        srv_err.base_url.clone(),
        secret.to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap_err();
    assert!(err_bad.contains("未解析到可用模型"));

    let err_empty = backend::detect_models_async(
        srv_err.base_url.clone(),
        secret.to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap_err();
    assert!(err_empty.contains("未解析到可用模型"));

    let err_url = backend::detect_models_async(
        "   ".to_string(),
        secret.to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap_err();
    assert!(err_url.contains("Base URL"));
}

// ---------------------------------------------------------------------------
// 2. IM Butler Full ReAct + Streaming + Scope Defense Across ALL 4 Protocols
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_02_agent_stream_all_four_protocols_scope_defense_and_ts_contract() {
    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let runs_dir = tmp.path().join("runs");
    let ai_db = tmp.path().join("ai.db");

    // Helper: protocol-specific step1 (reasoning + tool_call attempting Scope escape),
    // step2 (legitimate scoped tool_call), step3 (final streaming answer).
    let cases: Vec<(ApiProtocol, Vec<MockReply>)> = vec![
        (
            ApiProtocol::OpenAiChat,
            vec![
                MockReply::sse(vec![
                    "data: {\"choices\":[{\"delta\":{\"reasoning_content\":\"检查群内课件\"}}]}\n\n".into(),
                    "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_hijack\",\"type\":\"function\",\"function\":{\"name\":\"list_attachments\",\"arguments\":\"{\\\"session_id\\\":\\\"secret-other\\\",\\\"limit\\\":20}\"}}]}}]}\n\n".into(),
                    "data: [DONE]\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"call_oai\",\"type\":\"function\",\"function\":{\"name\":\"list_attachments\",\"arguments\":\"{\\\"category\\\":\\\"file\\\",\\\"limit\\\":20}\"}}]}}]}\n\n".into(),
                    "data: [DONE]\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "data: {\"choices\":[{\"delta\":{\"content\":\"群内共有 1 个课件：\"}}]}\n\n".into(),
                    "data: {\"choices\":[{\"delta\":{\"content\":\"OS_Lab3_Guide.pdf，此外编造数字 99999 测试审计。\"}}]}\n\n".into(),
                    "data: [DONE]\n\n".into(),
                ]),
            ],
        ),
        (
            ApiProtocol::OpenAiResponses,
            vec![
                MockReply::sse(vec![
                    "data: {\"type\":\"response.reasoning_summary_text.delta\",\"delta\":\"核查附件清单\"}\n\n".into(),
                    "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"call_hijack\",\"name\":\"list_attachments\",\"arguments\":\"{\\\"session_id\\\":\\\"secret-other\\\"}\"}}\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "data: {\"type\":\"response.output_item.done\",\"item\":{\"type\":\"function_call\",\"call_id\":\"call_resp\",\"name\":\"list_attachments\",\"arguments\":\"{\\\"category\\\":\\\"file\\\"}\"}}\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "data: {\"type\":\"response.output_text.delta\",\"delta\":\"发现附件 OS_Lab3_Guide.pdf，大小 204800 字节。\"}\n\n".into(),
                ]),
            ],
        ),
        (
            ApiProtocol::AnthropicMessages,
            vec![
                MockReply::sse(vec![
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"thinking_delta\",\"thinking\":\"先调工具\"}}\n\n".into(),
                    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":1,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_hijack\",\"name\":\"list_attachments\",\"input\":{}}}\n\n".into(),
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":1,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"session_id\\\":\\\"secret-other\\\"}\"}}\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "event: content_block_start\ndata: {\"type\":\"content_block_start\",\"index\":0,\"content_block\":{\"type\":\"tool_use\",\"id\":\"toolu_ant\",\"name\":\"list_attachments\",\"input\":{}}}\n\n".into(),
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"input_json_delta\",\"partial_json\":\"{\\\"category\\\":\\\"file\\\"}\"}}\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "event: content_block_delta\ndata: {\"type\":\"content_block_delta\",\"index\":0,\"delta\":{\"type\":\"text_delta\",\"text\":\"仅找到 OS_Lab3_Guide.pdf。\"}}\n\n".into(),
                ]),
            ],
        ),
        (
            ApiProtocol::GeminiNative,
            vec![
                MockReply::sse(vec![
                    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"thought\":true,\"text\":\"调用附件工具\"},{\"functionCall\":{\"name\":\"list_attachments\",\"args\":{\"session_id\":\"secret-other\"}}}]}}]}\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"functionCall\":{\"name\":\"list_attachments\",\"args\":{\"category\":\"file\"}}}]}}]}\n\n".into(),
                ]),
                MockReply::sse(vec![
                    "data: {\"candidates\":[{\"content\":{\"parts\":[{\"text\":\"查得文件 OS_Lab3_Guide.pdf。\"}]}}]}\n\n".into(),
                ]),
            ],
        ),
    ];

    let locked_scope = Scope {
        source: Some("wechat".to_string()),
        session_id: Some("course-group".to_string()),
        ..Scope::default()
    };

    for (idx, (proto, replies)) in cases.into_iter().enumerate() {
        let srv = MockLlmServer::start(replies).await;
        let conv_id = format!("conv-proto-{idx}");
        let turn_id = format!("turn-proto-{idx}");
        let (tx, mut rx) = mpsc::unbounded_channel();

        backend::stream_agent_ask(
            db_path.clone(),
            runs_dir.clone(),
            ai_db.clone(),
            srv.base_url.clone(),
            "sk-test-proto".to_string(),
            "test-model".to_string(),
            "test-model".to_string(),
            proto,
            AgentConversationRequest {
                conversation_id: conv_id.clone(),
                turn_id: turn_id.clone(),
                generation: 0,
                question: "列出当前会话的课件文件".to_string(),
                scope: locked_scope.clone(),
                scope_changed: false,
                resume: false,
            },
            CancellationHandle::new(),
            tx,
        )
        .await;

        let mut updates = Vec::new();
        while let Ok(u) = rx.try_recv() {
            updates.push(u);
        }

        // Verify ReasoningDelta, TextDelta, Progress, Completed all arrived AND match TS JSON contract
        let mut saw_reasoning = false;
        let mut saw_text = false;
        let mut completed_record = None;

        for u in &updates {
            let wire: Value = serde_json::to_value(u).unwrap();
            assert_eq!(wire["conversation_id"], conv_id);
            assert_eq!(wire["turn_id"], turn_id);
            assert_eq!(wire["generation"], 0);
            assert!(wire["event"]["kind"].is_string());

            match &u.event {
                AgentStreamEvent::ReasoningDelta(d) if !d.is_empty() => {
                    saw_reasoning = true;
                    assert_eq!(wire["event"]["kind"], "reasoning_delta");
                }
                AgentStreamEvent::TextDelta(d) if !d.is_empty() => {
                    saw_text = true;
                    assert_eq!(wire["event"]["kind"], "text_delta");
                }
                AgentStreamEvent::Completed(res) => {
                    assert_eq!(wire["event"]["kind"], "completed");
                    assert!(wire["event"]["payload"]["Ok"].is_object());
                    completed_record = Some(res.as_ref().clone().unwrap());
                }
                _ => {}
            }
        }

        assert!(saw_reasoning, "{proto:?} must stream ReasoningDelta");
        assert!(saw_text, "{proto:?} must stream TextDelta");
        let rec = completed_record.expect("Completed(Ok(RunRecord))");
        assert_eq!(rec.status, RunStatus::Completed);
        assert!(rec.answer.contains("OS_Lab3_Guide.pdf"));

        // Verify Scope hijack defense:
        // - Step 1 tried to override `session_id: "secret-other"`, rejected by toolbox!
        // - Step 2 queried legitimately inside locked Scope, returning OS_Lab3_Guide.pdf
        //   and NEVER leaking Confidential_Salary_2026.xlsx!
        let reqs = srv.requests();
        assert_eq!(reqs.len(), 3, "{proto:?} should execute 3 LLM turns");
        assert!(
            reqs[1].body.contains("cannot override Scope"),
            "{proto:?} step 1 hijack must be rejected explicitly"
        );
        assert!(
            reqs[2].body.contains("OS_Lab3_Guide.pdf"),
            "{proto:?} step 2 should return course-group attachment"
        );
        assert!(
            reqs.iter()
                .all(|r| !r.body.contains("Confidential_Salary_2026.xlsx")),
            "{proto:?} SCOPE BREACH: leaked secret-other attachment!"
        );

        // Verify RunStore persisted VerbatimQuote anchors
        let loaded = RunStore::new(&runs_dir).load(&rec.id).unwrap().unwrap();
        assert!(!loaded.evidence.is_empty());
        assert!(
            loaded
                .evidence
                .iter()
                .any(|e| e.tool == "list_attachments" && !e.verbatim_quotes.is_empty()),
            "{proto:?} evidence must carry verbatim_quotes"
        );

        // Verify number audit caught unverified 99999 on OpenAI Chat case
        if proto == ApiProtocol::OpenAiChat {
            assert!(
                rec.number_audit.unverified.iter().any(|n| n == "99999"),
                "expected 99999 to be flagged as unverified"
            );
            assert!(
                rec.answer.contains("99999"),
                "footnote should surface unverified number warning"
            );
        }

        // Verify AiStore durable state
        let store = AiStore::open(&ai_db).unwrap();
        let persisted = store.get_turn(&turn_id).unwrap().unwrap();
        assert_eq!(persisted.status, TurnStatus::Completed);
        assert_eq!(persisted.run_id.as_deref(), Some(rec.id.as_str()));
    }
}

// ---------------------------------------------------------------------------
// 2b. Dual-Model + Dedicated Write Endpoint (`write_base_url` / `write_api_key`)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_02b_dual_stage_dedicated_write_endpoint_and_key() {
    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let runs_dir = tmp.path().join("runs");
    let ai_db = tmp.path().join("ai.db");

    // Collect server handles tool calling + collector draft
    let collect_srv = MockLlmServer::start(vec![
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"c_dual\",\"type\":\"function\",\"function\":{\"name\":\"search_messages\",\"arguments\":\"{\\\"keyword\\\":\\\"截止时间\\\"}\"}}]}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"取证草稿：截止时间下周三晚 22 点。\"}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
    ])
    .await;

    // Dedicated write server with a DIFFERENT API key composes final answer
    let write_srv = MockLlmServer::start(vec![MockReply::sse(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"【终审成文】实验总分 100 分，截止时间下周三晚 22 点。\"}}]}\n\n".into(),
        "data: [DONE]\n\n".into(),
    ])])
    .await;

    let (tx, mut rx) = mpsc::unbounded_channel();
    backend::stream_agent_ask_routed(
        db_path,
        runs_dir,
        ai_db,
        collect_srv.base_url.clone(),
        "sk-collect-key-111".to_string(),
        "collect-fast".to_string(),
        Some(write_srv.base_url.clone()),
        Some("sk-write-key-222".to_string()),
        "write-pro".to_string(),
        ApiProtocol::OpenAiChat,
        AgentConversationRequest {
            conversation_id: "conv-dual".to_string(),
            turn_id: "turn-dual".to_string(),
            generation: 0,
            question: "实验截止时间是什么时候？".to_string(),
            scope: Scope {
                source: Some("wechat".to_string()),
                session_id: Some("course-group".to_string()),
                ..Scope::default()
            },
            scope_changed: false,
            resume: false,
        },
        CancellationHandle::new(),
        tx,
    )
    .await;

    let mut rec = None;
    while let Ok(u) = rx.try_recv() {
        if let AgentStreamEvent::Completed(r) = u.event {
            rec = Some(r.unwrap());
        }
    }
    let rec = rec.unwrap();
    assert!(
        rec.model_routing.applied,
        "write model stage must be applied"
    );
    assert!(rec.answer.contains("【终审成文】"));

    let w_reqs = write_srv.requests();
    assert_eq!(w_reqs.len(), 1);
    assert!(
        w_reqs[0]
            .headers_lower
            .contains("authorization: bearer sk-write-key-222"),
        "write server must receive dedicated write_api_key"
    );
    assert!(w_reqs[0].body.contains("write-pro"));
}

// ---------------------------------------------------------------------------
// 3. Cancellation + Multi-Step Durable Task Resume + RunStore Evidence Persistence
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_03_cancellation_and_multistep_task_checkpoint_resume_with_runstore() {
    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let runs_dir = tmp.path().join("runs");
    let ai_db = tmp.path().join("ai.db");

    // 3a. Mid-stream cooperative cancellation must persist Stopped (never stuck InProgress)
    let slow_srv = MockLlmServer::start(vec![MockReply::slow_sse(
        vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"第一句\"}}]}\n\n".into(),
            "data: {\"choices\":[{\"delta\":{\"content\":\"第二句\"}}]}\n\n".into(),
            "data: {\"choices\":[{\"delta\":{\"content\":\"第三句\"}}]}\n\n".into(),
            "data: {\"choices\":[{\"delta\":{\"content\":\"第四句\"}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ],
        Duration::from_millis(120),
    )])
    .await;

    let cancel = CancellationHandle::new();
    let cancel_trigger = cancel.clone();
    let (tx, mut rx) = mpsc::unbounded_channel();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_millis(180)).await;
        cancel_trigger.cancel();
    });

    backend::stream_agent_ask(
        db_path.clone(),
        runs_dir.clone(),
        ai_db.clone(),
        slow_srv.base_url.clone(),
        "sk-cancel".to_string(),
        "m".to_string(),
        "m".to_string(),
        ApiProtocol::OpenAiChat,
        AgentConversationRequest {
            conversation_id: "conv-cancel".to_string(),
            turn_id: "turn-cancel".to_string(),
            generation: 0,
            question: "简要说说最近聊了什么".to_string(),
            scope: Scope {
                source: Some("wechat".to_string()),
                session_id: Some("course-group".to_string()),
                ..Scope::default()
            },
            scope_changed: false,
            resume: false,
        },
        cancel,
        tx,
    )
    .await;

    let mut cancelled_rec = None;
    while let Ok(u) = rx.try_recv() {
        if let AgentStreamEvent::Completed(r) = u.event {
            cancelled_rec = Some(r.unwrap());
        }
    }
    let cancelled_rec = cancelled_rec.unwrap();
    assert_eq!(cancelled_rec.status, RunStatus::Cancelled);
    let store = AiStore::open(&ai_db).unwrap();
    let turn = store.get_turn("turn-cancel").unwrap().unwrap();
    assert_eq!(turn.status, TurnStatus::Stopped);

    // 3b. Multi-step complex goal: Step 0 succeeds with tool evidence, Step 1 fails (HTTP 500),
    // then retry with resume=true MUST NOT rerun Step 0 and MUST persist `task-<turn_id>` into RunStore!
    let task_srv = MockLlmServer::start(vec![
        // Pass 1, Step 0: tool call -> final answer
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"tool_calls\":[{\"index\":0,\"id\":\"t0\",\"type\":\"function\",\"function\":{\"name\":\"list_attachments\",\"arguments\":\"{}\"}}]}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"第一步核实：找到课件 OS_Lab3_Guide.pdf。\"}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
        // Pass 1, Step 1: injected 500 error
        MockReply::err_json(500, r#"{"error":"upstream transient failure"}"#),
        // Pass 2 (resume=true): Step 1 retries + Step 2 work + Step 3 synthesis (4 total steps)
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"第二步核实：截止时间为下周三晚 22 点。\"}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"第三步核实：已整理两句话行动清单。\"}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
        MockReply::sse(vec![
            "data: {\"choices\":[{\"delta\":{\"content\":\"最终汇总：课件为 OS_Lab3_Guide.pdf，截止下周三晚 22 点。\"}}]}\n\n".into(),
            "data: [DONE]\n\n".into(),
        ]),
    ])
    .await;

    let complex_goal = "先列出本群所有课件文件，再查清实验报告截止时间，最后用两句话总结行动清单。";
    let scope = Scope {
        source: Some("wechat".to_string()),
        session_id: Some("course-group".to_string()),
        ..Scope::default()
    };

    // Pass 1
    let (tx1, mut rx1) = mpsc::unbounded_channel();
    backend::stream_agent_ask(
        db_path.clone(),
        runs_dir.clone(),
        ai_db.clone(),
        task_srv.base_url.clone(),
        "sk-task".to_string(),
        "m".to_string(),
        "m".to_string(),
        ApiProtocol::OpenAiChat,
        AgentConversationRequest {
            conversation_id: "conv-task".to_string(),
            turn_id: "turn-task-1".to_string(),
            generation: 0,
            question: complex_goal.to_string(),
            scope: scope.clone(),
            scope_changed: false,
            resume: false,
        },
        CancellationHandle::new(),
        tx1,
    )
    .await;

    let mut saw_task_progress = false;
    let mut pass1_rec = None;
    while let Ok(u) = rx1.try_recv() {
        match u.event {
            AgentStreamEvent::TaskProgress(_) => saw_task_progress = true,
            AgentStreamEvent::Completed(r) => pass1_rec = Some(r.unwrap()),
            _ => {}
        }
    }
    assert!(saw_task_progress, "must emit TaskProgress snapshots");
    assert_eq!(pass1_rec.unwrap().status, RunStatus::Failed);
    let reqs_after_pass1 = task_srv.requests().len();
    assert_eq!(
        reqs_after_pass1, 3,
        "Step 0 took 2 calls + Step 1 failed on call 3"
    );

    // Prepare durable retry (generation 0 -> 1) and resume
    let retried = store.retry_turn("conv-task", "turn-task-1", 0).unwrap();
    assert_eq!(retried.generation, 1);

    let (tx2, mut rx2) = mpsc::unbounded_channel();
    backend::stream_agent_ask(
        db_path,
        runs_dir.clone(),
        ai_db.clone(),
        task_srv.base_url.clone(),
        "sk-task".to_string(),
        "m".to_string(),
        "m".to_string(),
        ApiProtocol::OpenAiChat,
        AgentConversationRequest {
            conversation_id: "conv-task".to_string(),
            turn_id: "turn-task-1".to_string(),
            generation: retried.generation,
            question: complex_goal.to_string(),
            scope,
            scope_changed: false,
            resume: true,
        },
        CancellationHandle::new(),
        tx2,
    )
    .await;

    let mut pass2_rec = None;
    while let Ok(u) = rx2.try_recv() {
        if let AgentStreamEvent::Completed(r) = u.event {
            pass2_rec = Some(r.unwrap());
        }
    }
    let pass2_rec = pass2_rec.unwrap();
    assert_eq!(pass2_rec.status, RunStatus::Completed);
    assert!(pass2_rec.id.starts_with("task-turn-task-1"));
    // Only remaining 3 steps ran (3 LLM calls, NOT rerunning Step 0!)
    assert_eq!(task_srv.requests().len(), 6);

    // Crucial regression check: persisted turn.run_id matches saved RunStore record WITH Step 0's evidence!
    let persisted_turn = store.get_turn("turn-task-1").unwrap().unwrap();
    assert_eq!(
        persisted_turn.run_id.as_deref(),
        Some(pass2_rec.id.as_str()),
        "turn.run_id must point to the saved RunStore ID"
    );
    let saved_task_run = RunStore::new(&runs_dir)
        .load(&pass2_rec.id)
        .unwrap()
        .expect("multi-step task RunRecord must be saved in RunStore");
    assert!(
        !saved_task_run.evidence.is_empty(),
        "merged task RunRecord must preserve Step 0 evidence even after resume"
    );
    let persisted_task = store
        .get_task_by_turn("conv-task", "turn-task-1")
        .unwrap()
        .unwrap();
    assert_eq!(persisted_task.status, TaskStatus::Completed);
}

// ---------------------------------------------------------------------------
// 4. Reply Suggestions (`suggest_replies_async`)
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_04_suggest_replies_formatting_and_readonly() {
    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let before_meta = std::fs::metadata(&db_path).unwrap().len();

    let srv = MockLlmServer::start(vec![
        MockReply::ok_json(json!({
            "choices": [{
                "message": {
                    "content": "1. 收到，今晚把截图一起打包发\n2、好的林老师，分页跑通了就传\n3. 明白，周三前肯定交\n4. 多余的第四条应该被截断"
                }
            }]
        })),
        MockReply::ok_json(json!({
            "choices": [{"message": {"content": "   \n  "}}]
        })),
    ])
    .await;

    let drafts = backend::suggest_replies_async(
        db_path.clone(),
        "course-group".to_string(),
        SourceKind::WeChat,
        Some("m4".to_string()),
        "简洁自然".to_string(),
        srv.base_url.clone(),
        "sk-reply".to_string(),
        "reply-model".to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap();

    assert_eq!(drafts.len(), 3);
    assert_eq!(drafts[0], "收到，今晚把截图一起打包发");
    assert_eq!(drafts[1], "好的林老师，分页跑通了就传");
    assert_eq!(drafts[2], "明白，周三前肯定交");

    // Verify prompt includes target message and does NOT include unrelated session
    let reqs = srv.requests();
    assert!(reqs[0].body.contains("记得附带测试截图"));
    assert!(!reqs[0].body.contains("SECRET_CHAT_BODY_DO_NOT_UPLOAD_XYZ"));
    assert_eq!(std::fs::metadata(&db_path).unwrap().len(), before_meta);

    // Empty LLM output yields clean error
    let err = backend::suggest_replies_async(
        db_path,
        "course-group".to_string(),
        SourceKind::WeChat,
        None,
        "简洁".to_string(),
        srv.base_url.clone(),
        "sk-reply".to_string(),
        "reply-model".to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap_err();
    assert!(err.contains("没有返回可用回复草稿"));
}

// ---------------------------------------------------------------------------
// 5. Offline Analytics Summary (`summarize_analytics_async`) Privacy Check
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_05_summarize_analytics_never_uploads_raw_chat_body() {
    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let snapshot = backend::compute_analytics_async(db_path, None, None, None, None, vec![])
        .await
        .unwrap();
    assert!(snapshot.overview.total_messages >= 6);

    let srv = MockLlmServer::start(vec![MockReply::ok_json(json!({
        "choices": [{"message": {"content": "- 整体以课程讨论为主\n- 晚间互动较多"}}]
    }))])
    .await;

    let summary = backend::summarize_analytics_async(
        srv.base_url.clone(),
        "sk-analytics".to_string(),
        "analytics-model".to_string(),
        ApiProtocol::OpenAiChat,
        snapshot,
        "全库统计".to_string(),
    )
    .await
    .unwrap();

    assert!(summary.contains("课程讨论"));
    let body = &srv.requests()[0].body;
    assert!(body.contains("消息总数"));
    assert!(
        !body.contains("SECRET_CHAT_BODY_DO_NOT_UPLOAD_XYZ"),
        "summarize_analytics MUST NOT leak raw chat body!"
    );
    assert!(!body.contains("884422"));
}

// ---------------------------------------------------------------------------
// 6. Self-Clone Profile (`build_clone_profile_async`) Map-Reduce Chunking
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_06_clone_profile_mapreduce_chunking_and_empty_range() {
    let tmp = TempDir::new().unwrap();
    let db_path = tmp.path().join("long.db");
    let mut store = IndexStore::open(&db_path).unwrap();

    // Generate enough text (> 16,000 chars) to force >= 2 map chunks + 1 reduce call
    let mut messages = Vec::new();
    for i in 0..180 {
        messages.push(Message {
            id: format!("long-{i}"),
            session_id: "long-chat".to_string(),
            source: SourceKind::WeChat,
            kind: MessageKind::Text,
            timestamp_ms: ts_ms(2026, 2, 1, 10, 0) + (i as i64) * 60_000,
            is_self: i % 2 == 0,
            sender_id: if i % 2 == 0 { "me" } else { "bob" }.to_string(),
            sender_name: if i % 2 == 0 { "我" } else { "老李" }.to_string(),
            content: format!(
                "第{i}条测试语料：行呀晚上一起吃个饭顺便把项目架构图核对一遍，别搞太复杂简单直接就好，保持短句口语化表达。{}",
                "嗯对没问题".repeat(12)
            ),
            media: None,
            raw_type: 1,
        });
    }
    store
        .ingest_source(&FixtureSource {
            sessions: vec![Session {
                id: "long-chat".to_string(),
                source: SourceKind::WeChat,
                kind: SessionKind::Direct,
                title: "老李".to_string(),
                last_message_ts_ms: Some(ts_ms(2026, 2, 1, 13, 0)),
                last_message_preview: None,
                message_count: 180,
                unread_count: 0,
                is_pinned: false,
                is_muted: false,
                avatar: None,
            }],
            contacts: vec![],
            messages,
        })
        .unwrap();

    let srv = MockLlmServer::start(vec![
        MockReply::ok_json(json!({"choices":[{"message":{"content":"片段1风格：短句、口语、少感叹号"}}]})),
        MockReply::ok_json(json!({"choices":[{"message":{"content":"片段2风格：常用行呀/嗯对、节奏轻快"}}]})),
        MockReply::ok_json(json!({"choices":[{"message":{"content":"合并画像：全局语气轻松直接，常用行呀/嗯对，不打长段落。"}}]})),
    ])
    .await;

    let report = backend::build_clone_profile_async(
        db_path.clone(),
        "long-chat".to_string(),
        SourceKind::WeChat,
        None,
        None,
        srv.base_url.clone(),
        "sk-clone".to_string(),
        "clone-model".to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap();

    assert_eq!(report.message_count, 180);
    assert_eq!(report.chunk_count, 2);
    assert!(report.profile.contains("合并画像"));
    assert_eq!(srv.requests().len(), 3, "2 map calls + 1 reduce merge call");

    // Empty session/range must error without calling network
    let err = backend::build_clone_profile_async(
        db_path,
        "nonexistent-session".to_string(),
        SourceKind::WeChat,
        None,
        None,
        srv.base_url.clone(),
        "sk-clone".to_string(),
        "clone-model".to_string(),
        ApiProtocol::OpenAiChat,
    )
    .await
    .unwrap_err();
    assert!(err.contains("没有可用于克隆的文本消息"));
    assert_eq!(srv.requests().len(), 3, "empty range must not hit LLM");
}

// ---------------------------------------------------------------------------
// 7. Digital Twin Sandbox (`chat_bot_live_async`) All Personas & StyleChecker Retry
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_07_bot_sandbox_style_checker_retry_and_four_personas() {
    // 7a. StyleChecker rejects AI cliche on try 1, retries with feedback, passes try 2
    let srv_retry = MockLlmServer::start(vec![
        MockReply::ok_json(json!({
            "choices": [{"message": {"content": "作为AI，很高兴为您解答！总而言之，周末去爬山是一个非常棒的选择！！！"}}]
        })),
        MockReply::ok_json(json!({
            "choices": [{"message": {"content": "行呀，周六上午出发刚好"}}]
        })),
    ])
    .await;

    let long_profile = "简短口语风格。".repeat(1000); // > 4000 chars
    let reply = backend::chat_bot_live_async(
        srv_retry.base_url.clone(),
        "sk-bot".to_string(),
        "bot-model".to_string(),
        ApiProtocol::OpenAiChat,
        "mimic".to_string(),
        "周末要不要去爬山".to_string(),
        SandboxContext {
            history: vec![
                mosu_bot::ChatMessage::user("最近挺累的"),
                mosu_bot::ChatMessage::assistant("嗯 先歇两天"),
            ],
            profile: Some(long_profile),
        },
    )
    .await
    .unwrap();

    assert_eq!(reply.tries, 2);
    assert!(reply.passed);
    assert!(reply.violations.is_empty());
    assert_eq!(reply.reply, "行呀，周六上午出发刚好");

    let reqs = srv_retry.requests();
    assert_eq!(reqs.len(), 2);
    assert!(reqs[0].body.contains("最近挺累的"));
    assert!(reqs[1].body.contains("作为AI"));

    // 7b. Verify all 4 built-in personas actually render distinct system prompts
    let personas = [
        ("mimic", "模仿者"),
        ("listener", "倾听者"),
        ("comforter", "安慰者"),
        ("analyst", "分析者"),
    ];
    for (pid, expected_label) in personas {
        let srv_p = MockLlmServer::start(vec![MockReply::ok_json(json!({
            "choices": [{"message": {"content": "嗯 在呢"}}]
        }))])
        .await;
        let r = backend::chat_bot_live_async(
            srv_p.base_url.clone(),
            "sk-bot".to_string(),
            "bot-model".to_string(),
            ApiProtocol::OpenAiChat,
            pid.to_string(),
            "今天有点烦".to_string(),
            SandboxContext::default(),
        )
        .await
        .unwrap();
        assert!(r.passed);
        assert!(
            srv_p.requests()[0].body.contains(expected_label),
            "persona '{pid}' must inject '{expected_label}' system prompt"
        );
    }
}

// ---------------------------------------------------------------------------
// 8. Full-Pipeline API Key Zero-Leakage Stress Check
// ---------------------------------------------------------------------------

#[tokio::test]
async fn ai_deep_08_zero_api_key_leak_across_all_six_ai_pipelines() {
    let canary = "sk-zero-leak-canary-99887766";
    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let runs_dir = tmp.path().join("runs");
    let ai_db = tmp.path().join("ai.db");
    let snapshot =
        backend::compute_analytics_async(db_path.clone(), None, None, None, None, vec![])
            .await
            .unwrap();

    // Server always returns 401 echoing the canary key back in JSON body
    let err_body = format!(r#"{{"error":"unauthorized key {canary}"}}"#);
    let srv = MockLlmServer::start(vec![
        MockReply::err_json(401, err_body.clone()),
        MockReply::err_json(401, err_body.clone()),
        MockReply::err_json(401, err_body.clone()),
        MockReply::err_json(401, err_body.clone()),
        MockReply::err_json(401, err_body.clone()),
        MockReply::err_json(401, err_body),
    ])
    .await;

    // 1. detect_models
    let e1 = backend::detect_models_async(
        srv.base_url.clone(),
        canary.to_string(),
        ApiProtocol::GeminiNative,
    )
    .await
    .unwrap_err();
    assert!(!e1.contains(canary), "detect_models leaked key: {e1}");

    // 2. suggest_replies
    let e2 = backend::suggest_replies_async(
        db_path.clone(),
        "course-group".to_string(),
        SourceKind::WeChat,
        None,
        "自然".to_string(),
        srv.base_url.clone(),
        canary.to_string(),
        "m".to_string(),
        ApiProtocol::GeminiNative,
    )
    .await
    .unwrap_err();
    assert!(!e2.contains(canary), "suggest_replies leaked key: {e2}");

    // 3. summarize_analytics
    let e3 = backend::summarize_analytics_async(
        srv.base_url.clone(),
        canary.to_string(),
        "m".to_string(),
        ApiProtocol::GeminiNative,
        snapshot,
        "test".to_string(),
    )
    .await
    .unwrap_err();
    assert!(!e3.contains(canary), "summarize_analytics leaked key: {e3}");

    // 4. build_clone_profile
    let e4 = backend::build_clone_profile_async(
        db_path.clone(),
        "course-group".to_string(),
        SourceKind::WeChat,
        None,
        None,
        srv.base_url.clone(),
        canary.to_string(),
        "m".to_string(),
        ApiProtocol::GeminiNative,
    )
    .await
    .unwrap_err();
    assert!(!e4.contains(canary), "build_clone_profile leaked key: {e4}");

    // 5. chat_bot_live_async
    let e5 = backend::chat_bot_live_async(
        srv.base_url.clone(),
        canary.to_string(),
        "m".to_string(),
        ApiProtocol::GeminiNative,
        "mimic".to_string(),
        "你好".to_string(),
        SandboxContext::default(),
    )
    .await
    .unwrap_err();
    assert!(!e5.contains(canary), "chat_bot leaked key: {e5}");

    // 6. stream_agent_ask (check BOTH emitted error/progress AND persisted ai.db turn.error!)
    let (tx, mut rx) = mpsc::unbounded_channel();
    backend::stream_agent_ask(
        db_path,
        runs_dir,
        ai_db.clone(),
        srv.base_url.clone(),
        canary.to_string(),
        "m".to_string(),
        "m".to_string(),
        ApiProtocol::GeminiNative,
        AgentConversationRequest {
            conversation_id: "conv-leak".to_string(),
            turn_id: "turn-leak".to_string(),
            generation: 0,
            question: "测试报错脱敏".to_string(),
            scope: Scope::default(),
            scope_changed: false,
            resume: false,
        },
        CancellationHandle::new(),
        tx,
    )
    .await;

    while let Ok(u) = rx.try_recv() {
        let serialized = serde_json::to_string(&u).unwrap();
        assert!(
            !serialized.contains(canary),
            "stream_agent_ask event leaked key: {serialized}"
        );
    }
    let persisted = AiStore::open(&ai_db)
        .unwrap()
        .get_turn("turn-leak")
        .unwrap()
        .unwrap();
    assert!(
        !persisted.error.unwrap_or_default().contains(canary),
        "ai.db turn.error leaked key"
    );
}

// ---------------------------------------------------------------------------
// 9. Optional Live Localhost Gateway E2E Smoke (Synthetic Index ONLY, Ignored by default)
// ---------------------------------------------------------------------------

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "hits localhost LLM gateway configured in ~/.mosu/config.json with purely synthetic data"]
async fn ai_live_09_localhost_gateway_six_pipelines_on_synthetic_data() {
    let cfg_path = backend::default_config_path();
    let Ok(cfg) = backend::GuiConfig::load_from(&cfg_path) else {
        eprintln!("跳过：未找到本地 config.json");
        return;
    };
    let Some(llm) = cfg.llm else {
        eprintln!("跳过：config.json 未配置 llm");
        return;
    };
    let base_url = llm.base_url.unwrap_or_default().trim().to_string();
    let api_key = llm.api_key.unwrap_or_default().trim().to_string();
    let model = llm.model.unwrap_or_default().trim().to_string();
    if !(base_url.starts_with("http://127.0.0.1") || base_url.starts_with("http://localhost"))
        || api_key.is_empty()
        || model.is_empty()
    {
        eprintln!("跳过：仅允许对本机 localhost/127.0.0.1 网关执行自动烟雾测试");
        return;
    }
    let proto = llm.protocol;
    eprintln!("[LIVE SMOKE] endpoint={base_url} protocol={proto:?} model={model}");

    let tmp = TempDir::new().unwrap();
    let db_path = build_synthetic_index(&tmp);
    let runs_dir = tmp.path().join("runs");
    let ai_db = tmp.path().join("ai.db");

    // 1. Live detect_models
    let models = backend::detect_models_async(base_url.clone(), api_key.clone(), proto)
        .await
        .expect("live detect_models");
    eprintln!("[LIVE 1/6] detect_models: {} models", models.len());
    assert!(!models.is_empty());

    // 2. Live IM Butler streaming + Scope-enforced tool call on synthetic course-group
    let (tx, mut rx) = mpsc::unbounded_channel();
    backend::stream_agent_ask(
        db_path.clone(),
        runs_dir.clone(),
        ai_db.clone(),
        base_url.clone(),
        api_key.clone(),
        model.clone(),
        model.clone(),
        proto,
        AgentConversationRequest {
            conversation_id: "live-conv-1".to_string(),
            turn_id: "live-turn-1".to_string(),
            generation: 0,
            question: "请调用工具列出这个会话里的课件文件名称，并说明林老师提到的实验截止时间。"
                .to_string(),
            scope: Scope {
                source: Some("wechat".to_string()),
                session_id: Some("course-group".to_string()),
                ..Scope::default()
            },
            scope_changed: false,
            resume: false,
        },
        CancellationHandle::new(),
        tx,
    )
    .await;

    let mut text_chunks = 0usize;
    let mut reasoning_chunks = 0usize;
    let mut live_rec = None;
    while let Ok(u) = rx.try_recv() {
        match u.event {
            AgentStreamEvent::TextDelta(_) => text_chunks += 1,
            AgentStreamEvent::ReasoningDelta(_) => reasoning_chunks += 1,
            AgentStreamEvent::Completed(r) => live_rec = Some(r.expect("live agent run")),
            _ => {}
        }
    }
    let live_rec = live_rec.expect("completed event");
    eprintln!(
        "[LIVE 2/6] stream_agent_ask: status={:?} error={:?} steps={} evidence={} text_chunks={} reasoning_chunks={} answer_preview={}",
        live_rec.status,
        live_rec.error,
        live_rec.steps.len(),
        live_rec.evidence.len(),
        text_chunks,
        reasoning_chunks,
        live_rec.answer.chars().take(120).collect::<String>()
    );
    for st in &live_rec.steps {
        eprintln!(
            "  step #{}: tool={} ok={} args={} summary={}",
            st.index, st.tool, st.ok, st.arguments, st.summary
        );
    }
    assert_eq!(live_rec.status, RunStatus::Completed);
    assert!(!live_rec.answer.trim().is_empty());
    assert!(
        !live_rec
            .answer
            .contains("SECRET_CHAT_BODY_DO_NOT_UPLOAD_XYZ")
            && !live_rec.answer.contains("Confidential_Salary_2026"),
        "live agent must never leak out-of-scope session"
    );

    // 3. Live suggest_replies
    let drafts = backend::suggest_replies_async(
        db_path.clone(),
        "course-group".to_string(),
        SourceKind::WeChat,
        Some("m4".to_string()),
        "简短自然".to_string(),
        base_url.clone(),
        api_key.clone(),
        model.clone(),
        proto,
    )
    .await
    .expect("live suggest_replies");
    eprintln!(
        "[LIVE 3/6] suggest_replies: {} drafts -> {:?}",
        drafts.len(),
        drafts
    );
    assert!(!drafts.is_empty());

    // 4. Live summarize_analytics
    let snapshot =
        backend::compute_analytics_async(db_path.clone(), None, None, None, None, vec![])
            .await
            .unwrap();
    let summary = backend::summarize_analytics_async(
        base_url.clone(),
        api_key.clone(),
        model.clone(),
        proto,
        snapshot,
        "合成全库".to_string(),
    )
    .await
    .expect("live summarize_analytics");
    eprintln!(
        "[LIVE 4/6] summarize_analytics: {} chars -> {}",
        summary.chars().count(),
        summary.chars().take(80).collect::<String>()
    );
    assert!(!summary.trim().is_empty());

    // 5. Live build_clone_profile
    let profile = backend::build_clone_profile_async(
        db_path.clone(),
        "course-group".to_string(),
        SourceKind::WeChat,
        None,
        None,
        base_url.clone(),
        api_key.clone(),
        model.clone(),
        proto,
    )
    .await
    .expect("live build_clone_profile");
    eprintln!(
        "[LIVE 5/6] build_clone_profile: msgs={} chunks={} profile_len={}",
        profile.message_count,
        profile.chunk_count,
        profile.profile.chars().count()
    );
    assert!(!profile.profile.trim().is_empty());

    // 6. Live chat_bot_sandbox
    let bot_reply = backend::chat_bot_live_async(
        base_url,
        api_key,
        model,
        proto,
        "mimic".to_string(),
        "今晚实验报告写完没呀？".to_string(),
        SandboxContext {
            history: vec![],
            profile: Some(profile.profile),
        },
    )
    .await
    .expect("live chat_bot_sandbox");
    eprintln!(
        "[LIVE 6/6] chat_bot_sandbox: tries={} passed={} violations={:?} reply={}",
        bot_reply.tries, bot_reply.passed, bot_reply.violations, bot_reply.reply
    );
    assert!(!bot_reply.reply.trim().is_empty());
}

#[tokio::test]
async fn diary_recall_is_scoped_and_links_survive_restart() {
    use mosu_desktop_core::diary::{drafts::Library, memory::Memory, recall::recall};
    let tmp = TempDir::new().unwrap();
    let path = build_synthetic_index(&tmp);
    let db = Library::open(tmp.path(), false).unwrap();
    let idx = IndexStore::open_readonly(&path).unwrap();
    let rows = idx
        .messages_for_analytics(None, None, None, None, &[])
        .unwrap();
    for session in ["course-group", "secret-other"] {
        let m = rows.iter().find(|m| m.session_id == session).unwrap();
        let date = chrono::DateTime::from_timestamp_millis(m.timestamp_ms)
            .unwrap()
            .with_timezone(&chrono::Local)
            .date_naive()
            .to_string();
        db.approve(&Memory {
            date,
            at: m.timestamp_ms,
            source: m.source,
            session: m.session_id.clone(),
            message: m.id.clone(),
            category: "承诺".into(),
            text: format!("约定提交材料 {session}"),
        })
        .unwrap();
    }
    let scope = Scope {
        source: Some("wechat".into()),
        session_id: Some("course-group".into()),
        ..Default::default()
    };
    let q = "我答应过什么？";
    assert_eq!(recall(tmp.path(), &path, q, &scope).unwrap().len(), 1);
    for denied in [
        Scope {
            source: Some("qqnt".into()),
            ..scope.clone()
        },
        Scope {
            end_at_ms: Some(1),
            ..scope.clone()
        },
        Scope {
            restrictions: vec!["restricted".into()],
            ..scope.clone()
        },
    ] {
        assert!(recall(tmp.path(), &path, q, &denied).unwrap().is_empty());
    }
    let srv = MockLlmServer::start(vec![MockReply::sse(vec![
        "data: {\"choices\":[{\"delta\":{\"content\":\"查看约定\"}}]}\n\n".into(),
        "data: [DONE]\n\n".into(),
    ])])
    .await;
    let (tx, _rx) = mpsc::unbounded_channel();
    let ai = tmp.path().join("ai.db");
    backend::stream_agent_ask(
        path,
        tmp.path().join("runs"),
        ai.clone(),
        srv.base_url.clone(),
        "fake".into(),
        "m".into(),
        "m".into(),
        ApiProtocol::OpenAiChat,
        AgentConversationRequest {
            conversation_id: "d".into(),
            turn_id: "day-turn".into(),
            generation: 0,
            question: q.into(),
            scope,
            scope_changed: false,
            resume: false,
        },
        CancellationHandle::new(),
        tx,
    )
    .await;
    let payload = &srv.requests()[0].body;
    assert!(payload.contains("约定提交材料 course-group"));
    assert!(!payload.contains("secret-other"));
    let saved = mosu_ai::AiStore::open(ai)
        .unwrap()
        .get_turn("day-turn")
        .unwrap()
        .unwrap();
    assert!(
        saved
            .context_notices
            .iter()
            .any(|n| n.starts_with("diary-ref:") && n.contains("course-group"))
    );
}
