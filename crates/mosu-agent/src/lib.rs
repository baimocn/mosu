//! Unified read-only IM butler AI engine for `mosu`:
//! - 9-family model catalog & stage model routing (`models`)
//! - Hardware-enforced read-only SQL sandbox + analytics tool box (`tools`)
//! - Multi-agent branch tree with lane color inheritance & 3-layer settlement (`tree`)
//! - Pooled number anti-hallucination audit & 5-stage / 6-forbidden contract (`audit`)
//! - Persistent run records & real-time broadcast event stream (`runs`)
//! - Async pluggable `AgentLlm` & ReAct `AgentEngine` (`engine`)

pub mod audit;
pub mod context;
pub mod engine;
pub mod models;
pub mod pi;
pub mod runs;
pub mod scope_update;
pub mod summary;
pub mod task;
pub mod tools;
pub mod tree;

pub const CRATE_NAME: &str = "mosu-agent";

pub use audit::{
    ContractEvaluationInput, ContractReport, ForbiddenRuleId, ForbiddenViolation, NumberAuditEntry,
    NumberAuditReport, NumberAuditStatus, PipelineStage, StageEvaluation, StageStatusCode,
    audit_numbers, classify_tool_stage, evaluate_contract, extract_inference_sentences,
    extract_numbers, has_number_source, is_structural_number,
};
pub use context::{
    AssembledContext, ContextBudget, ContextInput, RequestBudgetFit, ToolCompaction,
    assemble_context, compact_tool_results, estimate_message_tokens, estimate_messages_tokens,
    estimate_text_tokens, estimate_tool_definitions_tokens, fit_request_budget,
    prior_conclusions_stale,
};
pub use engine::{
    AgentEngine, AgentLlm, AskOptions, CancellationHandle, DEFAULT_SYSTEM_PROMPT,
    LlmCompletionRequest, LlmCompletionResponse, LlmMessage, LlmRole, LlmStreamDelta, LlmToolCall,
    OpenAiAgentLlm,
};
pub use models::{
    ALL_FAMILIES, ApiProtocol, DetectedModel, EndpointConfig, EndpointModelEntry,
    ModelAvailability, ModelCatalog, ModelCatalogItem, ModelFamilyGroup, ModelFamilyId,
    ModelFamilyInfo, StageModelRouting, StageModelSpec, build_catalog, classify_model_family,
    detect_models_from_endpoint, infer_model_limits, is_model_enabled, parse_detected_models_json,
};
pub use runs::{
    AgentEvent, AgentStep, MAX_RUNS, RunRecord, RunStatus, RunStore, RunSummary, default_runs_dir,
    make_run_id,
};
pub use scope_update::{
    ScopeCorrection, ScopeUpdateOutcome, ScopeUpdateRequest, apply_scope_correction,
    derive_scope_update,
};
pub use summary::{
    build_summary, build_summary_with_revision, find_turn_reference, recall_turn, render_summary,
};
pub use task::{
    PlannedStep, ResumeReport, StepContext, StepFailure, StepFailureKind, StepOutcome,
    TaskExecutor, TaskPlan, TaskRunSummary, TaskSpec, build_task, execute_task, plan_task,
    prepare_resume,
};
pub use tools::{
    AgentToolBox, AttachmentListItem, ChatStatsPayload, DbHealthReport, EvidenceItem,
    EvidenceScope, EvidenceSource, ToolDefinition, VerbatimQuote,
};
pub use tree::{
    ADOPT_MARKER, BranchNode, BranchState, BranchTree, LANE_COLORS, ReceiptStatus,
    SettlementReport, UnsettledBranchInfo, lane_color, parse_adopt_marks,
};

#[cfg(test)]
mod tests {
    use std::collections::{BTreeSet, VecDeque};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};

    use async_trait::async_trait;
    use chrono::{Local, TimeZone};
    use mosu_index::IndexStore;
    use mosu_model::{
        ChatDataSource, Contact, MediaRef, Message, MessageKind, MessageQuery, ResolvedMedia,
        Result, Session, SessionKind, SourceKind,
    };
    use serde_json::json;

    use super::*;

    static TEST_SEQ: AtomicU64 = AtomicU64::new(0);

    struct TempWorkDir(PathBuf);

    impl TempWorkDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("mosu_agent_test_{tag}_{pid}_{seq}"));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }

        fn db_path(&self) -> PathBuf {
            self.0.join("unified.db")
        }

        fn runs_dir(&self) -> PathBuf {
            self.0.join("runs")
        }
    }

    impl Drop for TempWorkDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn local_ts_ms(year: i32, month: u32, day: u32, hour: u32, min: u32, sec: u32) -> i64 {
        Local
            .with_ymd_and_hms(year, month, day, hour, min, sec)
            .single()
            .expect("valid local datetime")
            .timestamp_millis()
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

    fn seed_test_db(db_path: &std::path::Path) {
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
                last_message_ts_ms: Some(local_ts_ms(2026, 2, 10, 23, 15, 0)),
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
                    timestamp_ms: local_ts_ms(2026, 1, 15, 9, 30, 0),
                    is_self: false,
                    sender_id: "wxid_alice".to_string(),
                    sender_name: "爱丽丝".to_string(),
                    content: "今天一起研究 Rust 异步架构和 SQLite 沙箱吧".to_string(),
                    media: None,
                    raw_type: 1,
                },
                Message {
                    id: "wx_2".to_string(),
                    session_id: "wxid_alice".to_string(),
                    source: SourceKind::WeChat,
                    kind: MessageKind::Text,
                    timestamp_ms: local_ts_ms(2026, 1, 15, 9, 32, 0),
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
                    timestamp_ms: local_ts_ms(2026, 2, 10, 23, 15, 0),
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
                last_message_ts_ms: Some(local_ts_ms(2026, 2, 11, 1, 20, 0)),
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
                    timestamp_ms: local_ts_ms(2026, 2, 11, 1, 10, 0),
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
                    timestamp_ms: local_ts_ms(2026, 2, 11, 1, 20, 0),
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

    struct ScriptedMockLlm {
        model: String,
        responses: Mutex<VecDeque<LlmCompletionResponse>>,
    }

    impl ScriptedMockLlm {
        fn new(model: &str, responses: Vec<LlmCompletionResponse>) -> Self {
            Self {
                model: model.to_string(),
                responses: Mutex::new(responses.into()),
            }
        }
    }

    #[async_trait]
    impl AgentLlm for ScriptedMockLlm {
        fn model_name(&self) -> &str {
            &self.model
        }

        async fn complete(&self, _request: LlmCompletionRequest) -> Result<LlmCompletionResponse> {
            let mut guard = self.responses.lock().expect("lock mock responses");
            Ok(guard.pop_front().unwrap_or_else(|| LlmCompletionResponse {
                content: "默认回复".to_string(),
                tool_calls: Vec::new(),
                prompt_tokens: 10,
                completion_tokens: 10,
            }))
        }
    }

    // ------------------------------------------------------------------------
    // 1. 9-family model catalog & distinct_configured_model cross-check tests
    // ------------------------------------------------------------------------
    #[test]
    fn test_nine_model_families_and_distinct_routing() {
        // Model name takes strict precedence over transport provider name!
        let cases = [
            ("openai", "gpt-4.1-mini", ModelFamilyId::Gpt),
            ("openai", "o3-mini", ModelFamilyId::Gpt),
            ("openai", "claude-sonnet-4-5", ModelFamilyId::Claude),
            ("openai", "doubao-1-5-pro-32k", ModelFamilyId::Doubao),
            ("openai", "deepseek-r1", ModelFamilyId::DeepSeek),
            ("openai", "qwen-max-latest", ModelFamilyId::Qwen),
            ("openai", "glm-4-plus", ModelFamilyId::Glm),
            ("openai", "kimi-k2", ModelFamilyId::Kimi),
            ("openai", "gemini-2.5-pro", ModelFamilyId::Gemini),
            ("openai", "grok-3", ModelFamilyId::Grok),
        ];

        for (provider, model_id, expected) in cases {
            let info = classify_model_family(provider, model_id, "")
                .unwrap_or_else(|| panic!("expected family for {model_id}"));
            assert_eq!(
                info.id, expected,
                "provider={provider}, model_id={model_id} should classify as {expected:?}"
            );
        }

        // Three-state catalog assembly
        let endpoints = vec![
            EndpointConfig {
                id: "gateway".into(),
                label: "统一网关".into(),
                provider: "openai".into(),
                base_url: "https://gw.local/v1".into(),
                api_key: "sk-live".into(),
                enabled: true,
                models: vec![
                    EndpointModelEntry::new("claude-sonnet-4"),
                    EndpointModelEntry::new("deepseek-chat"),
                ],
            },
            EndpointConfig {
                id: "no-key".into(),
                label: "未配 Key 端点".into(),
                provider: "google".into(),
                base_url: "https://gemini.local/v1".into(),
                api_key: String::new(),
                enabled: true,
                models: vec![EndpointModelEntry::new("gemini-2.5-flash")],
            },
        ];
        let catalog = build_catalog(&endpoints, &["claude-*".to_string()]);
        assert_eq!(catalog.total_models, 3);
        assert_eq!(catalog.available_models, 1);

        let all_items: Vec<&ModelCatalogItem> = catalog
            .families
            .iter()
            .flat_map(|g| g.models.iter())
            .collect();
        let claude = all_items
            .iter()
            .find(|i| i.model_id == "claude-sonnet-4")
            .unwrap();
        assert_eq!(claude.family, Some(ModelFamilyId::Claude));
        assert_eq!(claude.availability, ModelAvailability::Available);

        let ds = all_items
            .iter()
            .find(|i| i.model_id == "deepseek-chat")
            .unwrap();
        assert_eq!(ds.family, Some(ModelFamilyId::DeepSeek));
        assert_eq!(ds.availability, ModelAvailability::Disabled);

        let gem = all_items
            .iter()
            .find(|i| i.model_id == "gemini-2.5-flash")
            .unwrap();
        assert_eq!(gem.availability, ModelAvailability::Unconfigured);

        // Stage model routing & distinct_configured_model predicate
        let distinct_route = StageModelRouting::dual_stage(
            StageModelSpec::new("deepseek-chat"),
            StageModelSpec::new("claude-sonnet-4"),
        );
        assert!(distinct_route.distinct_configured_model());
        assert!(!distinct_route.same_model_configured());
        assert!(distinct_route.status_label().contains("异构交叉核验"));

        // Same model across two different endpoints is still NOT distinct!
        let same_route = StageModelRouting::dual_stage(
            StageModelSpec::new("deepseek-chat").with_endpoint("ep1", "网关A", "openai"),
            StageModelSpec::new("deepseek-chat").with_endpoint("ep2", "网关B", "deepseek"),
        );
        assert!(!same_route.distinct_configured_model());
        assert!(same_route.same_model_configured());
        assert!(same_route.status_label().contains("同模型配置"));

        let single_route = StageModelRouting::single_model("deepseek-chat");
        assert!(!single_route.distinct_configured_model());
        assert!(!single_route.same_model_configured());
        assert!(single_route.status_label().contains("单模型模式"));
    }

    // ------------------------------------------------------------------------
    // 2. AgentToolBox unrestricted read-only SQL + authorizer write rejection
    // ------------------------------------------------------------------------
    #[test]
    fn test_toolbox_readonly_sql_allowed_and_writes_rejected() {
        let tmp = TempWorkDir::new("toolbox");
        seed_test_db(&tmp.db_path());
        let toolbox = AgentToolBox::open(tmp.db_path()).expect("open AgentToolBox");

        // Arbitrary SELECT / aggregation / JOIN / CTE succeeds
        let (sql_res, sql_ev) = toolbox
            .execute_readonly_sql(
                "SELECT source, COUNT(*) AS cnt FROM unified_messages GROUP BY source ORDER BY source",
                50,
            )
            .expect("readonly SELECT should succeed");
        assert_eq!(sql_res.row_count, 2);
        assert_eq!(sql_ev.source, EvidenceSource::DbComputed);
        assert!(sql_ev.scope.is_some());

        // Write / DDL / PRAGMA / multi-statement must be rejected by SQLite Authorizer
        let forbidden_sqls = [
            "DELETE FROM unified_messages",
            "INSERT INTO unified_contacts (source, id, nickname, is_group) VALUES ('wechat', 'x', 'x', 0)",
            "UPDATE unified_messages SET content = 'hacked'",
            "DROP TABLE unified_messages",
            "PRAGMA journal_mode = DELETE",
            "SELECT 1; DROP TABLE unified_messages",
        ];
        for bad_sql in forbidden_sqls {
            let err = toolbox.execute_readonly_sql(bad_sql, 10);
            assert!(
                err.is_err(),
                "mutating/forbidden SQL must be rejected: {bad_sql}"
            );
        }

        // High-level structured tools & provenance tags
        let (schema, schema_ev) = toolbox.describe_schema().expect("describe_schema");
        assert!(schema.tables.iter().any(|t| t.name == "unified_messages"));
        assert_eq!(schema_ev.source, EvidenceSource::DbComputed);

        let (quotes, search_ev) = toolbox
            .search_messages("咖啡", None, 10)
            .expect("search_messages");
        assert_eq!(quotes.len(), 2);
        assert_eq!(search_ev.source, EvidenceSource::Verbatim);
        assert_eq!(search_ev.verbatim_quotes.len(), 2);

        let (sessions, sess_ev) = toolbox.list_sessions(10, None).expect("list_sessions");
        assert_eq!(sessions.len(), 2);
        assert_eq!(sess_ev.source, EvidenceSource::DbComputed);

        let (stats, stats_ev) = toolbox.chat_stats(None, None).expect("chat_stats");
        assert_eq!(stats.overview.total_messages, 5);
        assert_eq!(stats_ev.source, EvidenceSource::DbComputed);
        assert!(stats_ev.numbers.iter().any(|n| n == "5"));

        let (uprof, uprof_ev) = toolbox.user_profile(100).expect("user_profile");
        assert_eq!(uprof.total_messages, 5);
        assert_eq!(uprof.my_messages, 2);
        assert_eq!(uprof_ev.source, EvidenceSource::DbComputed);

        let (cprof, cprof_ev) = toolbox
            .contact_profile("wxid_alice", 100)
            .expect("contact_profile");
        assert_eq!(cprof.total_messages, 3);
        assert_eq!(cprof.contact_name, "爱丽丝");
        assert_eq!(cprof_ev.source, EvidenceSource::DbComputed);

        let (health, health_ev) = toolbox.db_health_check().expect("db_health_check");
        assert!(health.healthy);
        assert_eq!(health.messages_count, 5);
        assert_eq!(health.orphan_session_messages, 0);
        assert_eq!(health_ev.source, EvidenceSource::DbComputed);
    }

    // ------------------------------------------------------------------------
    // 3. BranchTree lane color inheritance & 3-layer recursive settlement
    // ------------------------------------------------------------------------
    #[test]
    fn test_branch_tree_color_inheritance_and_three_layer_settlement() {
        let mut tree = BranchTree::new();
        let root_a = tree.spawn_root("分析微信高频联系人");
        let root_b = tree.spawn_root("分析 QQ 群活跃时段");
        let child_a1 = tree
            .spawn_child(&root_a, "深入排查爱丽丝回复延迟")
            .expect("spawn child");
        let grand_a1 = tree
            .spawn_child(&child_a1, "核对深夜消息原文")
            .expect("spawn grandchild");

        // Top-level lanes get distinct fixed palette colors; child & grandchild inherit parent color
        let color_a = tree.find(&root_a).unwrap().lane_color.clone();
        let color_b = tree.find(&root_b).unwrap().lane_color.clone();
        assert_eq!(color_a, LANE_COLORS[0]);
        assert_eq!(color_b, LANE_COLORS[1]);
        assert_eq!(tree.find(&child_a1).unwrap().lane_color, color_a);
        assert_eq!(tree.find(&grand_a1).unwrap().lane_color, color_a);

        // Layer 1: all finish executing, but receipts are still Pending -> NOT settled
        for id in [&root_a, &root_b, &child_a1, &grand_a1] {
            tree.find_mut(id).unwrap().state = BranchState::Complete;
        }
        let report_before = tree.settlement_report();
        assert!(!report_before.settled);
        assert!(report_before.unsettled_ids.contains(&root_a));
        assert!(report_before.unsettled_ids.contains(&root_b));
        assert!(report_before.unsettled_ids.contains(&child_a1));

        // Layer 2 & 3: deliver grandchild to child_a1, child_a1 to root_a, root_a to main,
        // but leave root_b undelivered -> only root_b should remain in unsettled_ids!
        tree.mark_delivered(&grand_a1, &child_a1);
        tree.mark_delivered(&child_a1, &root_a);
        tree.mark_delivered(&root_a, "main");

        let partial = tree.settlement_report();
        assert!(!partial.settled);
        assert_eq!(partial.unsettled_ids, vec![root_b.clone()]);
        assert!(partial.settled_ids.contains(&root_a));
        assert!(partial.settled_ids.contains(&child_a1));
        assert!(partial.settled_ids.contains(&grand_a1));

        // Deliver root_b -> entire tree is now settled, even though none are `adopted` yet
        tree.mark_delivered(&root_b, "main");
        let settled = tree.settlement_report();
        assert!(settled.settled);
        assert!(settled.unsettled_ids.is_empty());
        assert!(settled.adopted_ids.is_empty());

        // Separate semantic layer: parent explicitly adopts root_a only
        let adopted = tree.apply_adopt_marks(
            &format!("结论已核对。\nmosu-accepted: {root_a} 数据口径一致"),
            "main",
        );
        assert_eq!(adopted, vec![root_a.clone()]);
        assert!(tree.find(&root_a).unwrap().delivered);
        assert!(tree.find(&root_a).unwrap().adopted);
        assert!(tree.find(&root_b).unwrap().delivered);
        assert!(!tree.find(&root_b).unwrap().adopted);
    }

    // ------------------------------------------------------------------------
    // 4. Pooled number audit & 5-stage contract with 6 forbidden rules
    // ------------------------------------------------------------------------
    #[test]
    fn test_pooled_number_audit_and_five_stage_six_forbidden_contract() {
        let mut primary_pool = BTreeSet::new();
        primary_pool.insert("2814".to_string());

        let mut relay_pool = BTreeSet::new();
        relay_pool.insert("642".to_string());

        let answer = "2026 年 2 月 10 日统计：你总共发了 2814 条消息，子代理查到群里 642 条，\
                      但我心算总共 9999 条。他可能在疏远你。";

        let audit = audit_numbers(answer, &primary_pool, &relay_pool);
        assert!(audit.primary_verified.contains(&"2814".to_string()));
        assert_eq!(audit.relayed, vec!["642".to_string()]);
        assert_eq!(audit.unverified, vec!["9999".to_string()]);
        // Date numbers (2026, 2, 10) are structurally exempted
        assert!(!audit.unverified.contains(&"2026".to_string()));
        assert_eq!(
            audit.inference_sentences,
            vec!["他可能在疏远你".to_string()]
        );

        let footnote = audit.markdown_footnote().expect("should generate footnote");
        assert!(footnote.contains("9999"));
        assert!(footnote.contains("642"));
        assert!(footnote.contains("他可能在疏远你"));

        // Trigger multiple forbidden rules simultaneously to verify mechanical detection
        let bad_ev = EvidenceItem {
            id: "ev_bad".to_string(),
            tool: "chat_stats".to_string(),
            summary: "缺少口径的统计 2814".to_string(),
            source: EvidenceSource::DbComputed,
            scope: None, // violates NoStatWithoutScope
            data: json!({ "total": 2814 }),
            numbers: vec!["2814".to_string()],
            verbatim_quotes: vec![VerbatimQuote {
                // violates NoStatAsQuote
                message_id: "m1".into(),
                session_id: "s1".into(),
                source: SourceKind::WeChat,
                sender_name: "Alice".into(),
                is_self: false,
                timestamp_ms: 1,
                content: "fake".into(),
            }],
        };

        let same_model = StageModelRouting::dual_stage(
            StageModelSpec::new("deepseek-chat"),
            StageModelSpec::new("deepseek-chat"), // violates NoSelfReview
        );
        let contract = evaluate_contract(&ContractEvaluationInput {
            answer: "他说「我不想聊了」，一共 9999 条", // violates NoQuoteWithoutRead & NoNumberWithoutSource
            tools_called: &["chat_stats".to_string()],
            evidence: &[bad_ev],
            number_audit: &audit,
            model_routing: &same_model,
            branches: &BranchTree::new(),
        });

        assert_eq!(contract.stages.len(), 5);
        assert!(!contract.ok_to_proceed);
        let violated_rules: Vec<ForbiddenRuleId> = contract
            .forbidden_violations
            .iter()
            .map(|v| v.rule)
            .collect();
        assert!(violated_rules.contains(&ForbiddenRuleId::NoNumberWithoutSource));
        assert!(violated_rules.contains(&ForbiddenRuleId::NoStatAsQuote));
        assert!(violated_rules.contains(&ForbiddenRuleId::NoQuoteWithoutRead));
        assert!(violated_rules.contains(&ForbiddenRuleId::NoSelfReview));
        assert!(violated_rules.contains(&ForbiddenRuleId::NoStatWithoutScope));

        // Verify Rule 3: NoAnswerWithoutEvidence
        let empty_audit = audit_numbers("凭空回答", &BTreeSet::new(), &BTreeSet::new());
        let empty_contract = evaluate_contract(&ContractEvaluationInput {
            answer: "凭空回答",
            tools_called: &[],
            evidence: &[],
            number_audit: &empty_audit,
            model_routing: &StageModelRouting::single_model("deepseek-chat"),
            branches: &BranchTree::new(),
        });
        assert!(
            empty_contract
                .forbidden_violations
                .iter()
                .any(|v| v.rule == ForbiddenRuleId::NoAnswerWithoutEvidence)
        );
    }

    // ------------------------------------------------------------------------
    // 5. End-to-end AgentEngine::ask (tools -> evidence -> audit -> RunStore)
    // ------------------------------------------------------------------------
    #[tokio::test]
    async fn test_agent_engine_end_to_end_and_run_persistence() {
        let tmp = TempWorkDir::new("e2e");
        seed_test_db(&tmp.db_path());

        let toolbox = Arc::new(AgentToolBox::open(tmp.db_path()).expect("open toolbox"));
        let collect_llm = Arc::new(ScriptedMockLlm::new(
            "deepseek-chat",
            vec![
                // Turn 1: call chat_stats + search_messages
                LlmCompletionResponse {
                    content: String::new(),
                    tool_calls: vec![
                        LlmToolCall {
                            id: "tc_1".into(),
                            name: "chat_stats".into(),
                            arguments: json!({}),
                        },
                        LlmToolCall {
                            id: "tc_2".into(),
                            name: "search_messages".into(),
                            arguments: json!({ "keyword": "咖啡", "limit": 5 }),
                        },
                    ],
                    prompt_tokens: 100,
                    completion_tokens: 40,
                },
                // Turn 2: collector draft
                LlmCompletionResponse {
                    content: "草稿：全库 5 条消息。".into(),
                    tool_calls: Vec::new(),
                    prompt_tokens: 200,
                    completion_tokens: 30,
                },
            ],
        ));
        let write_llm = Arc::new(ScriptedMockLlm::new(
            "claude-sonnet-4",
            vec![LlmCompletionResponse {
                content: "全库共有 5 条消息（本人发出 2 条），爱丽丝在原文中提到「这次咖啡厅讨论太棒了，下次继续」。".into(),
                tool_calls: Vec::new(),
                prompt_tokens: 180,
                completion_tokens: 45,
            }],
        ));

        let store = RunStore::new(tmp.runs_dir());
        let engine = AgentEngine::new(toolbox, collect_llm)
            .with_write_llm(write_llm)
            .with_run_store(store.clone());

        let mut rx = engine.subscribe_events();
        let record = engine
            .ask(
                "帮我统计全库消息数，并找一下和咖啡相关的原话",
                AskOptions::default(),
            )
            .await
            .expect("ask should succeed");

        assert_eq!(record.status, RunStatus::Completed);
        assert_eq!(record.steps.len(), 2);
        assert_eq!(record.evidence.len(), 2);
        assert!(record.model_routing.distinct_configured_model());
        assert!(record.model_routing.applied);
        assert!(record.number_audit.unverified.is_empty());
        assert!(record.contract.ok_to_proceed);
        assert!(record.contract.forbidden_violations.is_empty());

        // Verify events were emitted over broadcast channel
        let mut saw_started = false;
        let mut saw_completed = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                AgentEvent::RunStarted { .. } => saw_started = true,
                AgentEvent::RunCompleted { .. } => saw_completed = true,
                _ => {}
            }
        }
        assert!(saw_started && saw_completed);

        // Verify persisted run can be listed & loaded back from disk
        let listed = store.list(10).expect("list runs");
        assert_eq!(listed.len(), 1);
        assert_eq!(listed[0].id, record.id);
        assert_eq!(listed[0].evidence_count, 2);

        let loaded = store
            .load(&record.id)
            .expect("load run")
            .expect("run record should exist");
        assert_eq!(loaded.id, record.id);
        assert_eq!(loaded.raw_answer, record.raw_answer);
        assert_eq!(loaded.evidence.len(), 2);

        // Verify cooperative cancellation works immediately
        let cancel = CancellationHandle::new();
        cancel.cancel();
        let cancelled = engine
            .ask(
                "取消测试",
                AskOptions {
                    cancellation: Some(cancel),
                    persist: false,
                    ..AskOptions::default()
                },
            )
            .await
            .expect("cancelled ask should return Cancelled record");
        assert_eq!(cancelled.status, RunStatus::Cancelled);
    }

    struct EmptyHost;
    #[async_trait]
    impl crate::pi::HostTools for EmptyHost {
        fn definitions(&self) -> Vec<ToolDefinition> {
            vec![]
        }
        fn instructions(&self) -> String {
            String::new()
        }
        async fn execute(
            &self,
            _: &LlmToolCall,
            _: &CancellationHandle,
            _: Option<&mosu_ai::Scope>,
        ) -> std::result::Result<serde_json::Value, String> {
            Err("unexpected".into())
        }
    }

    #[tokio::test]
    async fn delegated_tools_cannot_widen_conversation_scope() {
        let tmp = TempWorkDir::new("scoped-delegate");
        seed_test_db(&tmp.db_path());
        let toolbox = Arc::new(AgentToolBox::open(tmp.db_path()).unwrap());
        let response = |name: &str, args: serde_json::Value| LlmCompletionResponse {
            content: String::new(),
            tool_calls: vec![LlmToolCall {
                id: name.into(),
                name: name.into(),
                arguments: args,
            }],
            prompt_tokens: 10,
            completion_tokens: 10,
        };
        let done = || LlmCompletionResponse {
            content: "完成".into(),
            tool_calls: vec![],
            prompt_tokens: 10,
            completion_tokens: 10,
        };
        let llm = Arc::new(ScriptedMockLlm::new(
            "mock",
            vec![
                response("delegate_tasks", json!({"goals":["核对当前范围"]})),
                response("db_health_check", json!({})),
                done(),
                done(),
            ],
        ));
        let engine = AgentEngine::new(toolbox, llm).with_host(Arc::new(EmptyHost));
        let opts = AskOptions {
            scope: Some(mosu_ai::Scope {
                source: Some("wechat".into()),
                session_id: Some("allowed".into()),
                ..Default::default()
            }),
            persist: false,
            ..Default::default()
        };
        let rec = engine.ask("核对当前范围", opts).await.unwrap();
        assert_eq!(rec.branches.total_count(), 1);
        assert!(rec.branches.roots[0].evidence.is_empty());
    }

    #[tokio::test]
    async fn test_agent_engine_delegate_branches_and_run_store_safety() {
        let tmp = TempWorkDir::new("delegate");
        seed_test_db(&tmp.db_path());

        let toolbox = Arc::new(AgentToolBox::open(tmp.db_path()).expect("open toolbox"));
        let mock_llm = Arc::new(ScriptedMockLlm::new(
            "deepseek-chat",
            vec![
                // Main turn 1: delegate one sub-task
                LlmCompletionResponse {
                    content: String::new(),
                    tool_calls: vec![LlmToolCall {
                        id: "tc_del".into(),
                        name: "delegate_tasks".into(),
                        arguments: json!({ "goals": ["核查只读库健康状态"] }),
                    }],
                    prompt_tokens: 50,
                    completion_tokens: 20,
                },
                // Subagent turn 1: call db_health_check
                LlmCompletionResponse {
                    content: String::new(),
                    tool_calls: vec![LlmToolCall {
                        id: "sub_tc_1".into(),
                        name: "db_health_check".into(),
                        arguments: json!({}),
                    }],
                    prompt_tokens: 40,
                    completion_tokens: 15,
                },
                // Subagent turn 2: return report with relayed number 8848
                LlmCompletionResponse {
                    content: "子代理体检完成，数据库健康，消息 5 条，专项参考码 8848。".into(),
                    tool_calls: Vec::new(),
                    prompt_tokens: 60,
                    completion_tokens: 25,
                },
                // Main turn 2: cite relayed number from subagent (plus primary tool call not executed)
                LlmCompletionResponse {
                    content: "数据库健康检查通过，参考子代理回报共 5 条消息，子代理提到 8848。"
                        .into(),
                    tool_calls: Vec::new(),
                    prompt_tokens: 100,
                    completion_tokens: 30,
                },
            ],
        ));

        let store = RunStore::new(tmp.runs_dir());
        let engine = AgentEngine::new(toolbox, mock_llm).with_run_store(store.clone());

        let mut rx = engine.subscribe_events();
        let rec = engine
            .ask("派发子代理做只读体检", AskOptions::default())
            .await
            .expect("delegated ask should succeed");

        assert_eq!(rec.branches.total_count(), 1);
        assert!(rec.settlement.settled);
        assert!(rec.branches.roots[0].delivered);
        assert!(!rec.branches.roots[0].adopted);

        // Verify BranchSpawned and BranchDelivered events fired
        let mut saw_spawned = false;
        let mut saw_delivered = false;
        while let Ok(ev) = rx.try_recv() {
            match ev {
                AgentEvent::BranchSpawned { .. } => saw_spawned = true,
                AgentEvent::BranchDelivered { .. } => saw_delivered = true,
                _ => {}
            }
        }
        assert!(saw_spawned && saw_delivered);

        // RunStore rejects path traversal IDs
        assert!(store.load("../escape").is_err());
        assert!(store.delete("../../etc/passwd").is_err());
    }
}
