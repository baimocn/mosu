use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use mosu_agent::{
    AgentEngine, AgentLlm, AgentToolBox, AskOptions, CancellationHandle, ContextBudget,
    ContextInput, LlmCompletionRequest, LlmCompletionResponse, LlmToolCall, RunStatus,
    StageModelRouting, StageModelSpec, assemble_context,
};
use mosu_ai::{Scope, Turn, TurnStatus};
use mosu_index::open_and_init;
use mosu_model::Result;
use serde_json::json;

static TEST_ID: AtomicU64 = AtomicU64::new(0);

struct TestDb(PathBuf);

impl TestDb {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "mosu_agent_1b_{}_{}.db",
            std::process::id(),
            TEST_ID.fetch_add(1, Ordering::Relaxed)
        ));
        let connection = open_and_init(&path).unwrap();
        for (id, source, session, timestamp, content) in [
            ("in-1", "wechat", "allowed", 100, "合成咖啡"),
            ("in-2", "wechat", "allowed", 150, "合成项目"),
            ("end-exclusive", "wechat", "allowed", 200, "范围外终点"),
            ("other-session", "wechat", "other", 150, "越界会话"),
            ("other-source", "qqnt", "allowed", 150, "越界平台"),
        ] {
            connection.execute(
                &format!("INSERT INTO unified_messages(source, id, session_id, kind, timestamp_ms, is_self, sender_id, sender_name, content, raw_type) VALUES ('{source}', '{id}', '{session}', 'text', {timestamp}, 0, 'synthetic', '合成联系人', '{content}', 0)"),
                [],
            ).unwrap();
        }
        Self(path)
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
        let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
    }
}

#[derive(Default)]
struct RecordingLlm {
    requests: Arc<Mutex<Vec<LlmCompletionRequest>>>,
    responses: Mutex<VecDeque<LlmCompletionResponse>>,
}

impl RecordingLlm {
    fn new(responses: Vec<LlmCompletionResponse>) -> Self {
        Self {
            requests: Arc::new(Mutex::new(Vec::new())),
            responses: Mutex::new(responses.into()),
        }
    }
}

#[async_trait]
impl AgentLlm for RecordingLlm {
    fn model_name(&self) -> &str {
        "synthetic-model"
    }

    async fn complete(&self, request: LlmCompletionRequest) -> Result<LlmCompletionResponse> {
        self.requests.lock().unwrap().push(request);
        Ok(self
            .responses
            .lock()
            .unwrap()
            .pop_front()
            .unwrap_or_else(|| LlmCompletionResponse {
                content: "合成最终回答".to_string(),
                ..LlmCompletionResponse::default()
            }))
    }
}

fn response(content: &str) -> LlmCompletionResponse {
    LlmCompletionResponse {
        content: content.to_string(),
        ..LlmCompletionResponse::default()
    }
}

fn scope() -> Scope {
    Scope {
        source: Some("wechat".to_string()),
        session_id: Some("allowed".to_string()),
        start_at_ms: Some(100),
        end_at_ms: Some(200),
        time_zone: Some("Asia/Shanghai".to_string()),
        restrictions: vec!["仅使用合成记录".to_string()],
    }
}

fn previous_turn(sequence: i64, question: &str, answer: &str) -> Turn {
    Turn {
        id: format!("turn-{sequence}"),
        conversation_id: "synthetic-conversation".to_string(),
        sequence,
        user_text: question.to_string(),
        assistant_text: answer.to_string(),
        status: TurnStatus::Completed,
        error: None,
        generation: 0,
        run_id: None,
        created_at_ms: sequence,
        updated_at_ms: sequence,
        context_notices: Vec::new(),
    }
}

#[tokio::test]
async fn records_multi_turn_scope_in_collection_and_composition_requests() {
    let db = TestDb::new();
    let collector = Arc::new(RecordingLlm::new(vec![
        LlmCompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: "call-1".to_string(),
                name: "chat_stats".to_string(),
                arguments: json!({}),
            }],
            ..LlmCompletionResponse::default()
        },
        response("取证草稿"),
    ]));
    let writer = Arc::new(RecordingLlm::new(vec![response("按最新修正成文")]));
    let collector_requests = collector.requests.clone();
    let writer_requests = writer.requests.clone();
    let engine = AgentEngine::new(Arc::new(AgentToolBox::open(&db.0).unwrap()), collector)
        .with_write_llm(writer);
    let turns = vec![
        previous_turn(1, "先统计咖啡", "旧范围回答"),
        previous_turn(2, "修正为项目，不要沿用咖啡", "已按项目修正"),
    ];
    let context = assemble_context(ContextInput {
        current_question: "继续按项目，只给范围内的结论",
        turns: &turns,
        scope: &scope(),
        budget: ContextBudget::default(),
        summary: None,
        stale_prior_conclusions: false,
    })
    .unwrap();
    let record = engine
        .ask(
            "继续按项目，只给范围内的结论",
            AskOptions {
                history: context.history,
                scope: Some(scope()),
                model_routing: Some(StageModelRouting::dual_stage(
                    StageModelSpec::new("collector"),
                    StageModelSpec::new("writer"),
                )),
                persist: false,
                ..AskOptions::default()
            },
        )
        .await
        .unwrap();

    assert_eq!(record.answer, "按最新修正成文");
    assert_eq!(record.evidence[0].data["overview"]["total_messages"], 2);
    let requests = collector_requests.lock().unwrap();
    let first = &requests[0];
    let names = first
        .tools
        .iter()
        .map(|tool| tool.name.as_str())
        .collect::<Vec<_>>();
    for forbidden in ["execute_readonly_sql", "db_health_check", "delegate_tasks"] {
        assert!(!names.contains(&forbidden));
    }
    let request_text = first
        .messages
        .iter()
        .map(|message| message.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(request_text.contains("先统计咖啡"));
    assert!(request_text.contains("修正为项目"));
    assert!(request_text.find("先统计咖啡").unwrap() < request_text.find("修正为项目").unwrap());
    assert!(request_text.contains("session_id=allowed"));
    assert_eq!(
        first
            .messages
            .iter()
            .filter(|message| message.content == "继续按项目，只给范围内的结论")
            .count(),
        1
    );
    let writer_requests = writer_requests.lock().unwrap();
    let writer_request = &writer_requests[0];
    assert_eq!(writer_request.model, "writer");
    assert!(
        writer_request
            .messages
            .iter()
            .any(|message| message.role == mosu_agent::LlmRole::System
                && message.content.contains("session_id=allowed"))
    );
    let writer_text = writer_request
        .messages
        .iter()
        .map(|message| message.content.as_str())
        .collect::<Vec<_>>()
        .join("\n");
    assert!(writer_text.contains("先统计咖啡"));
    assert!(writer_text.contains("修正为项目"));
    assert!(writer_text.contains("session_id=allowed"));
    assert_eq!(
        writer_text.matches("继续按项目，只给范围内的结论").count(),
        1
    );
}

#[test]
fn fixed_scope_rejects_sql_global_delegation_and_model_scope_overrides() {
    let db = TestDb::new();
    let toolbox = AgentToolBox::open(&db.0).unwrap();
    for (name, arguments) in [
        (
            "execute_readonly_sql",
            json!({"sql": "SELECT * FROM unified_messages"}),
        ),
        ("db_health_check", json!({})),
        ("delegate_tasks", json!({"goals": ["读取 other"]})),
        ("chat_stats", json!({"session_id": "other"})),
        (
            "search_messages",
            json!({"source": "qqnt", "keyword": "越界"}),
        ),
    ] {
        assert!(
            toolbox
                .execute_conversation_tool(name, &arguments, &scope())
                .is_err()
        );
    }
    let evidence = toolbox
        .execute_conversation_tool("search_messages", &json!({"keyword": "合成"}), &scope())
        .unwrap();
    let quotes = evidence.data.as_array().unwrap();
    assert_eq!(quotes.len(), 2);
    assert!(quotes.iter().all(|quote| quote["session_id"] == "allowed"));
    assert!(quotes.iter().all(|quote| quote["source"] == "wechat"));
    assert!(
        quotes
            .iter()
            .all(|quote| quote["timestamp_ms"].as_i64().unwrap() < 200)
    );

    let definitions = AgentToolBox::conversation_tool_definitions(&scope());
    assert!(definitions.iter().all(|tool| {
        let properties = tool.parameters["properties"].as_object().unwrap();
        !properties.contains_key("source") && !properties.contains_key("session_id")
    }));
    let stats = toolbox
        .execute_conversation_tool("chat_stats", &json!({}), &scope())
        .unwrap();
    assert_eq!(stats.data["overview"]["total_messages"], 2);
    assert_eq!(stats.data["top_sessions"].as_array().unwrap().len(), 1);
    let sessions = toolbox
        .execute_conversation_tool("list_sessions", &json!({}), &scope())
        .unwrap();
    assert_eq!(sessions.data.as_array().unwrap().len(), 1);
    assert_eq!(sessions.data[0]["source"], "wechat");
    assert_eq!(sessions.data[0]["session_id"], "allowed");
    for name in ["user_profile", "contact_profile"] {
        let profile = toolbox
            .execute_conversation_tool(name, &json!({}), &scope())
            .unwrap();
        assert_eq!(profile.data["total_messages"], 2);
    }

    let source_only = Scope {
        source: Some("wechat".to_string()),
        ..Scope::default()
    };
    assert!(
        toolbox
            .execute_conversation_tool("chat_stats", &json!({}), &source_only)
            .is_err()
    );
}

struct HangingLlm {
    started: Arc<tokio::sync::Notify>,
    dropped: Arc<AtomicBool>,
}

struct MarkDropped(Arc<AtomicBool>);
impl Drop for MarkDropped {
    fn drop(&mut self) {
        self.0.store(true, Ordering::SeqCst);
    }
}

#[async_trait]
impl AgentLlm for HangingLlm {
    fn model_name(&self) -> &str {
        "hanging-synthetic-model"
    }

    async fn complete(&self, _request: LlmCompletionRequest) -> Result<LlmCompletionResponse> {
        let _drop = MarkDropped(self.dropped.clone());
        self.started.notify_one();
        std::future::pending::<()>().await;
        unreachable!()
    }
}

#[tokio::test]
async fn stop_cancels_the_actual_in_flight_model_future() {
    let db = TestDb::new();
    let started = Arc::new(tokio::sync::Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let llm = Arc::new(HangingLlm {
        started: started.clone(),
        dropped: dropped.clone(),
    });
    let engine = Arc::new(AgentEngine::new(
        Arc::new(AgentToolBox::open(&db.0).unwrap()),
        llm,
    ));
    let cancellation = CancellationHandle::new();
    let task = {
        let engine = engine.clone();
        let cancellation = cancellation.clone();
        tokio::spawn(async move {
            engine
                .ask(
                    "合成问题",
                    AskOptions {
                        scope: Some(scope()),
                        cancellation: Some(cancellation),
                        persist: false,
                        ..AskOptions::default()
                    },
                )
                .await
                .unwrap()
        })
    };
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    cancellation.cancel();
    let record = tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.status, RunStatus::Cancelled);
    assert!(
        dropped.load(Ordering::SeqCst),
        "模型 future 必须被真正 drop，而非仅更新 UI"
    );
}

#[tokio::test]
async fn stop_also_cancels_the_composition_model_future() {
    let db = TestDb::new();
    let collector = Arc::new(RecordingLlm::new(vec![
        LlmCompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: "write-cancel-call".to_string(),
                name: "chat_stats".to_string(),
                arguments: json!({}),
            }],
            ..LlmCompletionResponse::default()
        },
        response("待成文草稿"),
    ]));
    let started = Arc::new(tokio::sync::Notify::new());
    let dropped = Arc::new(AtomicBool::new(false));
    let writer = Arc::new(HangingLlm {
        started: started.clone(),
        dropped: dropped.clone(),
    });
    let engine = Arc::new(
        AgentEngine::new(Arc::new(AgentToolBox::open(&db.0).unwrap()), collector)
            .with_write_llm(writer),
    );
    let cancellation = CancellationHandle::new();
    let task = {
        let engine = engine.clone();
        let cancellation = cancellation.clone();
        tokio::spawn(async move {
            engine
                .ask(
                    "合成成文取消",
                    AskOptions {
                        scope: Some(scope()),
                        model_routing: Some(StageModelRouting::dual_stage(
                            StageModelSpec::new("collector"),
                            StageModelSpec::new("writer"),
                        )),
                        cancellation: Some(cancellation),
                        persist: false,
                        ..AskOptions::default()
                    },
                )
                .await
                .unwrap()
        })
    };
    tokio::time::timeout(Duration::from_secs(1), started.notified())
        .await
        .unwrap();
    cancellation.cancel();
    let record = tokio::time::timeout(Duration::from_secs(1), task)
        .await
        .unwrap()
        .unwrap();
    assert_eq!(record.status, RunStatus::Cancelled);
    assert!(dropped.load(Ordering::SeqCst));
}
