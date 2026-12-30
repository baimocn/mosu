use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};

use mosu_ai::{
    AiStore, ExecutionEvent, ExecutionOutcome, ExecutionUpdate, Scope, StoreError, TaskPlanSource,
    TaskRecord, TaskStatus, TaskStep, TaskStepKind, TaskStepStatus, TurnStatus,
};
use rusqlite::Connection;

static NEXT_DB: AtomicU64 = AtomicU64::new(0);

struct TestDb(PathBuf);

impl TestDb {
    fn new(label: &str) -> Self {
        let id = NEXT_DB.fetch_add(1, Ordering::Relaxed);
        Self(std::env::temp_dir().join(format!(
            "mosu_ai_conversation_{label}_{}_{id}.db",
            std::process::id()
        )))
    }
}

impl Drop for TestDb {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
        let _ = std::fs::remove_file(self.0.with_extension("db-wal"));
        let _ = std::fs::remove_file(self.0.with_extension("db-shm"));
    }
}

fn update(
    event_id: &str,
    conversation_id: &str,
    turn_id: &str,
    generation: u64,
    event: ExecutionEvent,
) -> ExecutionUpdate {
    ExecutionUpdate {
        event_id: event_id.to_owned(),
        conversation_id: conversation_id.to_owned(),
        turn_id: turn_id.to_owned(),
        generation,
        run_id: Some(format!("run-{turn_id}-{generation}")),
        event,
    }
}

fn apply(store: &AiStore, update: &ExecutionUpdate) {
    assert_eq!(
        store.apply_execution_update(update).unwrap(),
        ExecutionOutcome::Applied
    );
}

#[test]
fn three_turns_two_conversations_reopen_and_idempotent_creation() {
    let path = TestDb::new("round_trips");
    {
        let store = AiStore::open(&path.0).unwrap();
        store.create_conversation("c1", "合成会话一").unwrap();
        store.create_conversation("c2", "合成会话二").unwrap();

        for (index, question) in ["第一问", "第二问", "第三问"].iter().enumerate() {
            let turn_id = format!("c1-t{index}");
            let turn = store.create_turn("c1", &turn_id, question).unwrap();
            assert_eq!(turn.sequence, index as i64 + 1);
            let duplicate = store.create_turn("c1", &turn_id, question).unwrap();
            assert_eq!(duplicate, turn);
            apply(
                &store,
                &update(
                    &format!("{turn_id}-text"),
                    "c1",
                    &turn_id,
                    0,
                    ExecutionEvent::AssistantText(format!("回答{}", index + 1)),
                ),
            );
            apply(
                &store,
                &update(
                    &format!("{turn_id}-done"),
                    "c1",
                    &turn_id,
                    0,
                    ExecutionEvent::Complete,
                ),
            );
        }
        store.create_turn("c2", "c2-t0", "另一会话").unwrap();
        apply(
            &store,
            &update("c2-t0-done", "c2", "c2-t0", 0, ExecutionEvent::Stop),
        );

        store.set_draft("c1", "仅会话一的草稿").unwrap();
        store.set_draft("c2", "仅会话二的草稿").unwrap();
        let scope = Scope {
            source: Some("wechat".to_owned()),
            session_id: Some("same-id".to_owned()),
            start_at_ms: Some(100),
            end_at_ms: Some(200),
            time_zone: Some("Asia/Shanghai".to_owned()),
            restrictions: vec!["只看合成记录".to_owned()],
        };
        store.set_scope("c1", &scope).unwrap();
    }

    let reopened = AiStore::open(&path.0).unwrap();
    let turns = reopened.list_turns("c1").unwrap();
    assert_eq!(turns.len(), 3);
    assert_eq!(
        turns.iter().map(|turn| turn.sequence).collect::<Vec<_>>(),
        [1, 2, 3]
    );
    assert_eq!(
        turns
            .iter()
            .map(|turn| turn.assistant_text.as_str())
            .collect::<Vec<_>>(),
        ["回答1", "回答2", "回答3"]
    );
    assert!(
        turns
            .iter()
            .all(|turn| turn.status == TurnStatus::Completed)
    );
    assert_eq!(reopened.list_turns("c2").unwrap().len(), 1);

    let c1 = reopened.get_conversation("c1").unwrap().unwrap();
    let c2 = reopened.get_conversation("c2").unwrap().unwrap();
    assert_eq!(c1.draft, "仅会话一的草稿");
    assert_eq!(c2.draft, "仅会话二的草稿");
    assert_eq!(c1.scope.session_id.as_deref(), Some("same-id"));
    assert_eq!(c2.scope, Scope::default());
}

#[test]
fn partial_text_terminal_retry_and_late_updates_are_durable() {
    let path = TestDb::new("lifecycle");
    let store = AiStore::open(&path.0).unwrap();
    store.create_conversation("c", "生命周期").unwrap();
    store.create_turn("c", "t", "合成问题").unwrap();

    let first = update(
        "e1",
        "c",
        "t",
        0,
        ExecutionEvent::AssistantText("部分".to_owned()),
    );
    apply(&store, &first);
    assert_eq!(
        store.apply_execution_update(&first).unwrap(),
        ExecutionOutcome::Duplicate
    );
    apply(
        &store,
        &update(
            "e2",
            "c",
            "t",
            0,
            ExecutionEvent::AssistantText("文本".to_owned()),
        ),
    );
    apply(&store, &update("e3", "c", "t", 0, ExecutionEvent::Complete));
    let completed = store.get_turn("t").unwrap().unwrap();
    assert_eq!(completed.assistant_text, "部分文本");
    assert_eq!(completed.status, TurnStatus::Completed);
    assert_eq!(completed.run_id.as_deref(), Some("run-t-0"));

    assert_eq!(
        store
            .apply_execution_update(&update(
                "late-terminal",
                "c",
                "t",
                0,
                ExecutionEvent::AssistantText("迟到".to_owned()),
            ))
            .unwrap(),
        ExecutionOutcome::TurnTerminal
    );
    let retried = store.retry_turn("c", "t", 0).unwrap();
    assert_eq!(retried.generation, 1);
    assert_eq!(retried.status, TurnStatus::InProgress);
    assert_eq!(retried.assistant_text, "");
    assert_eq!(store.retry_turn("c", "t", 0).unwrap(), retried);

    assert_eq!(
        store
            .apply_execution_update(&update(
                "late-generation",
                "c",
                "t",
                0,
                ExecutionEvent::AssistantText("旧代次".to_owned()),
            ))
            .unwrap(),
        ExecutionOutcome::StaleGeneration
    );
    apply(
        &store,
        &update(
            "retry-text",
            "c",
            "t",
            1,
            ExecutionEvent::AssistantText("新结果".to_owned()),
        ),
    );
    apply(
        &store,
        &update(
            "retry-failed",
            "c",
            "t",
            1,
            ExecutionEvent::Fail("合成错误".to_owned()),
        ),
    );
    let failed = store.get_turn("t").unwrap().unwrap();
    assert_eq!(failed.assistant_text, "新结果");
    assert_eq!(failed.status, TurnStatus::Failed);
    assert_eq!(failed.error.as_deref(), Some("合成错误"));

    let mut reused = update("retry-text", "c", "t", 1, ExecutionEvent::Complete);
    reused.run_id = Some("run-t-1".to_owned());
    assert!(matches!(
        store.apply_execution_update(&reused),
        Err(StoreError::Conflict(_))
    ));
    assert_eq!(store.get_turn("t").unwrap().unwrap(), failed);
}

#[test]
fn explicit_startup_recovery_marks_active_turn_interrupted_and_preserves_saved_text() {
    let path = TestDb::new("recovery");
    {
        let store = AiStore::open(&path.0).unwrap();
        store.create_conversation("c", "恢复").unwrap();
        store.create_turn("c", "active", "崩溃前输入").unwrap();
        apply(
            &store,
            &update(
                "saved-prefix",
                "c",
                "active",
                0,
                ExecutionEvent::AssistantText("已保存前缀".to_owned()),
            ),
        );
        store.create_turn("c", "stopped", "已停止输入").unwrap();
        apply(
            &store,
            &update("stop", "c", "stopped", 0, ExecutionEvent::Stop),
        );
    }

    let store = AiStore::open(&path.0).unwrap();
    assert_eq!(
        store.get_turn("active").unwrap().unwrap().status,
        TurnStatus::InProgress
    );
    assert_eq!(store.recover_interrupted().unwrap(), 1);
    let active = store.get_turn("active").unwrap().unwrap();
    assert_eq!(active.status, TurnStatus::Interrupted);
    assert_eq!(active.user_text, "崩溃前输入");
    assert_eq!(active.assistant_text, "已保存前缀");
    assert_eq!(active.run_id.as_deref(), Some("run-active-0"));
    assert_eq!(
        store.get_turn("stopped").unwrap().unwrap().status,
        TurnStatus::Stopped
    );
    assert_eq!(store.recover_interrupted().unwrap(), 0);

    let retry = store.retry_turn("c", "active", 0).unwrap();
    assert_eq!(retry.generation, 1);
    assert_eq!(retry.status, TurnStatus::InProgress);
}

#[test]
fn second_connection_for_memory_refresh_does_not_interrupt_active_turn() {
    let path = TestDb::new("two_connections");
    let active_store = AiStore::open(&path.0).unwrap();
    active_store.create_conversation("c", "双连接").unwrap();
    active_store
        .create_turn("c", "active", "仍在执行的问题")
        .unwrap();
    apply(
        &active_store,
        &update(
            "before-refresh",
            "c",
            "active",
            0,
            ExecutionEvent::AssistantText("刷新前".to_owned()),
        ),
    );

    // GUI memory refresh opens its own ordinary store connection.
    let refresh_store = AiStore::open(&path.0).unwrap();
    refresh_store
        .add_memory_candidate("c", "合成记忆", "test")
        .unwrap();
    let pending = refresh_store.list_memory_candidates(false).unwrap();
    assert_eq!(pending.len(), 1);
    assert_eq!(pending[0].thread_id, "c");
    assert!(!pending[0].approved);
    assert_eq!(
        refresh_store.get_turn("active").unwrap().unwrap().status,
        TurnStatus::InProgress
    );

    apply(
        &active_store,
        &update(
            "after-refresh",
            "c",
            "active",
            0,
            ExecutionEvent::AssistantText("刷新后".to_owned()),
        ),
    );
    let active = refresh_store.get_turn("active").unwrap().unwrap();
    assert_eq!(active.status, TurnStatus::InProgress);
    assert_eq!(active.assistant_text, "刷新前刷新后");

    apply(
        &active_store,
        &update("complete", "c", "active", 0, ExecutionEvent::Complete),
    );
    assert_eq!(
        refresh_store.get_turn("active").unwrap().unwrap().status,
        TurnStatus::Completed
    );
}

#[test]
fn legacy_memory_and_action_data_survive_versioned_migration() {
    let path = TestDb::new("legacy");
    {
        let conn = Connection::open(&path.0).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE memory_candidates (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                thread_id TEXT NOT NULL,
                content TEXT NOT NULL,
                source TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                approved INTEGER NOT NULL DEFAULT 0
            );
            CREATE TABLE memories (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                content TEXT NOT NULL,
                source TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            CREATE TABLE action_audit (
                id INTEGER PRIMARY KEY AUTOINCREMENT,
                action_kind TEXT NOT NULL,
                channel TEXT NOT NULL,
                target TEXT NOT NULL,
                preview TEXT NOT NULL,
                outcome TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL
            );
            INSERT INTO memories(content, source, created_at_ms)
                VALUES ('合成旧记忆', 'test', 1);
            INSERT INTO action_audit(action_kind, channel, target, preview, outcome, created_at_ms)
                VALUES ('send_text', 'test', 'synthetic', '旧审计', 'ok', 2);
            PRAGMA user_version = 0;
            "#,
        )
        .unwrap();
    }

    let store = AiStore::open(&path.0).unwrap();
    assert_eq!(store.list_actions(10).unwrap()[0].preview, "旧审计");
    let id = store
        .add_memory_candidate("legacy", "合成候选", "test")
        .unwrap();
    store.approve_memory(id).unwrap();
    assert!(
        store
            .list_memory_candidates(true)
            .unwrap()
            .iter()
            .any(|candidate| candidate.content == "合成候选")
    );

    let scope = Scope {
        source: Some("wechat".to_owned()),
        ..Scope::default()
    };
    store.create_conversation("c", "范围校验").unwrap();
    assert!(matches!(
        store.set_scope("c", &scope),
        Err(StoreError::InvalidInput(_))
    ));
    assert_eq!(
        store.get_conversation("c").unwrap().unwrap().scope,
        Scope::default()
    );
    store.set_draft("c", "范围失败后草稿仍独立").unwrap();
    assert_eq!(
        store.get_conversation("c").unwrap().unwrap().draft,
        "范围失败后草稿仍独立"
    );
}

#[test]
fn v2_schema_gains_context_notices_and_data_revision_columns() {
    let path = TestDb::new("migrate_v2");
    {
        let conn = Connection::open(&path.0).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE conversations (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                scope_json TEXT NOT NULL,
                draft TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE turns (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                sequence INTEGER NOT NULL,
                user_text TEXT NOT NULL,
                assistant_text TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL,
                run_id TEXT,
                generation INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                UNIQUE(conversation_id, sequence)
            );
            CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                through_sequence INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                summary_json TEXT NOT NULL
            );
            INSERT INTO conversations(id, title, created_at_ms, updated_at_ms, scope_json, draft)
                VALUES ('c', '旧会话', 1, 1, '{}', '');
            INSERT INTO turns(id, conversation_id, sequence, user_text, status, created_at_ms, updated_at_ms)
                VALUES ('t1', 'c', 1, '旧问题', 'completed', 1, 1);
            INSERT INTO conversation_summaries(conversation_id, through_sequence, updated_at_ms, summary_json)
                VALUES ('c', 1, 1, '{"conversation_id":"c","through_sequence":1,"updated_at_ms":1,"entries":[]}');
            PRAGMA user_version = 2;
            "#,
        )
        .unwrap();
    }

    let store = AiStore::open(&path.0).unwrap();
    // Additive migration keeps old rows and backfills sensible defaults.
    let turns = store.list_turns("c").unwrap();
    assert_eq!(turns.len(), 1);
    assert!(turns[0].context_notices.is_empty());
    let summary = store.get_summary("c").unwrap().unwrap();
    assert_eq!(summary.through_sequence, 1);
    assert_eq!(summary.data_revision, "");

    // The new columns are writable after migration.
    store
        .set_turn_context_notices("c", "t1", 0, &["降级提示".to_string()])
        .unwrap();
    assert_eq!(
        store.list_turns("c").unwrap()[0].context_notices,
        vec!["降级提示".to_string()]
    );
    store.invalidate_summary_revisions().unwrap();
    assert_eq!(
        store.get_summary("c").unwrap().unwrap().data_revision,
        "__invalidated__"
    );
}

fn sample_task(id: &str, conversation_id: &str) -> TaskRecord {
    let now = 1_000_i64;
    TaskRecord {
        id: id.to_string(),
        conversation_id: conversation_id.to_string(),
        turn_id: id.to_string(),
        generation: 0,
        goal: "先统计再总结".to_string(),
        status: TaskStatus::Running,
        plan_source: TaskPlanSource::Planned,
        steps: vec![
            TaskStep {
                id: format!("{id}-0"),
                index: 0,
                kind: TaskStepKind::Work,
                title: "统计".to_string(),
                question: "统计消息量".to_string(),
                status: TaskStepStatus::Done,
                evidence_ids: vec!["ev-1".to_string()],
                result: "共 10 条".to_string(),
                run_id: Some("run-1".to_string()),
                error: None,
                started_at_ms: Some(now),
                finished_at_ms: Some(now + 1),
            },
            TaskStep {
                id: format!("{id}-1"),
                index: 1,
                kind: TaskStepKind::Synthesis,
                title: "总结".to_string(),
                question: "总结".to_string(),
                status: TaskStepStatus::Todo,
                evidence_ids: Vec::new(),
                result: String::new(),
                run_id: None,
                error: None,
                started_at_ms: None,
                finished_at_ms: None,
            },
        ],
        checkpoints: Vec::new(),
        delivery: None,
        error: None,
        base_scope: Scope::default(),
        base_data_revision: "10:1:10:100".to_string(),
        created_at_ms: now,
        updated_at_ms: now,
    }
}

#[test]
fn tasks_persist_across_reopen_and_are_scoped_per_conversation() {
    let path = TestDb::new("tasks_roundtrip");
    {
        let store = AiStore::open(&path.0).unwrap();
        store.create_conversation("c1", "会话一").unwrap();
        store.create_conversation("c2", "会话二").unwrap();
        store.save_task(&sample_task("turn-a", "c1")).unwrap();
        store.save_task(&sample_task("turn-b", "c2")).unwrap();
    }

    // Reopen: task rows survive and are isolated by conversation.
    let store = AiStore::open(&path.0).unwrap();
    let c1 = store.list_tasks("c1").unwrap();
    assert_eq!(c1.len(), 1);
    assert_eq!(c1[0].id, "turn-a");
    assert_eq!(c1[0].steps.len(), 2);
    assert_eq!(c1[0].steps[0].status, TaskStepStatus::Done);
    assert_eq!(c1[0].steps[0].result, "共 10 条");
    assert_eq!(store.list_tasks("c2").unwrap().len(), 1);
    assert!(store.get_task_by_turn("c1", "turn-b").unwrap().is_none());

    // Upsert by id updates in place rather than duplicating.
    let mut updated = c1[0].clone();
    updated.status = TaskStatus::Completed;
    updated.delivery = Some("已完成".to_string());
    store.save_task(&updated).unwrap();
    let reloaded = store.get_task("turn-a").unwrap().unwrap();
    assert_eq!(reloaded.status, TaskStatus::Completed);
    assert_eq!(reloaded.delivery.as_deref(), Some("已完成"));
    assert_eq!(store.list_tasks("c1").unwrap().len(), 1);
}

#[test]
fn v2_schema_migrates_to_tasks_table_and_accepts_task_writes() {
    let path = TestDb::new("migrate_tasks");
    {
        let conn = Connection::open(&path.0).unwrap();
        conn.execute_batch(
            r#"
            CREATE TABLE conversations (
                id TEXT PRIMARY KEY,
                title TEXT NOT NULL,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                scope_json TEXT NOT NULL,
                draft TEXT NOT NULL DEFAULT ''
            );
            CREATE TABLE turns (
                id TEXT PRIMARY KEY,
                conversation_id TEXT NOT NULL,
                sequence INTEGER NOT NULL,
                user_text TEXT NOT NULL,
                assistant_text TEXT NOT NULL DEFAULT '',
                status TEXT NOT NULL,
                run_id TEXT,
                generation INTEGER NOT NULL DEFAULT 0,
                error TEXT,
                created_at_ms INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                UNIQUE(conversation_id, sequence)
            );
            CREATE TABLE conversation_summaries (
                conversation_id TEXT PRIMARY KEY,
                through_sequence INTEGER NOT NULL,
                updated_at_ms INTEGER NOT NULL,
                summary_json TEXT NOT NULL
            );
            INSERT INTO conversations(id, title, created_at_ms, updated_at_ms, scope_json, draft)
                VALUES ('c', '旧会话', 1, 1, '{}', '');
            PRAGMA user_version = 2;
            "#,
        )
        .unwrap();
    }

    let store = AiStore::open(&path.0).unwrap();
    // The additive migration must create the tasks table without touching old rows.
    assert!(store.list_tasks("c").unwrap().is_empty());
    store.save_task(&sample_task("turn-x", "c")).unwrap();
    assert_eq!(store.list_tasks("c").unwrap().len(), 1);
    assert_eq!(
        store.get_task("turn-x").unwrap().unwrap().goal,
        "先统计再总结"
    );
}

/// A task left `Running` by a killed process: step 0 done (with a durable
/// checkpoint), step 1 in flight (`Doing`), step 2 untouched.
fn crashed_running_task(id: &str, conversation_id: &str) -> TaskRecord {
    let now = 5_000_i64;
    let mut task = sample_task(id, conversation_id);
    task.status = TaskStatus::Running;
    task.steps[1].status = TaskStepStatus::Doing;
    task.steps[1].started_at_ms = Some(now);
    task.steps.push(TaskStep {
        id: format!("{id}-2"),
        index: 2,
        kind: TaskStepKind::Work,
        title: "待做".to_string(),
        question: "待做步骤".to_string(),
        status: TaskStepStatus::Todo,
        evidence_ids: Vec::new(),
        result: String::new(),
        run_id: None,
        error: None,
        started_at_ms: None,
        finished_at_ms: None,
    });
    task.checkpoints = vec![mosu_ai::TaskCheckpoint {
        id: format!("{id}-cp0"),
        after_step_index: 0,
        completed_step_ids: vec![format!("{id}-0")],
        evidence_ids: vec!["ev-1".to_string()],
        scope: Scope::default(),
        data_revision: "10:1:10:100".to_string(),
        note: "第 1 步已完成".to_string(),
        created_at_ms: now,
    }];
    task
}

#[test]
fn explicit_startup_recovery_converts_running_task_to_interrupted_and_preserves_boundary() {
    let path = TestDb::new("recover_running_task");
    {
        let store = AiStore::open(&path.0).unwrap();
        store.create_conversation("c", "崩溃恢复").unwrap();
        store.create_turn("c", "turn", "多步目标").unwrap();
        store.save_task(&crashed_running_task("turn", "c")).unwrap();
    }

    // A plain reopen (no explicit startup recovery) must NOT touch the running task,
    // so read-only maintenance cannot interrupt a genuinely active execution.
    {
        let store = AiStore::open(&path.0).unwrap();
        assert_eq!(
            store.get_task("turn").unwrap().unwrap().status,
            TaskStatus::Running
        );
    }

    let store = AiStore::open(&path.0).unwrap();
    assert_eq!(store.recover_interrupted().unwrap(), 1);

    let recovered = store.get_task("turn").unwrap().unwrap();
    assert_eq!(recovered.status, TaskStatus::Interrupted);
    assert!(recovered.status.is_resumable());
    // Steps and the last checkpoint are preserved for prepare_resume; the in-flight
    // Doing step is not reset here.
    assert_eq!(recovered.steps[0].status, TaskStepStatus::Done);
    assert_eq!(recovered.steps[0].result, "共 10 条");
    assert_eq!(recovered.steps[1].status, TaskStepStatus::Doing);
    assert_eq!(recovered.steps[2].status, TaskStepStatus::Todo);
    assert_eq!(recovered.checkpoints.len(), 1);
    assert_eq!(recovered.checkpoints[0].after_step_index, 0);

    // The owning turn is interrupted too, so the GUI retry gate accepts it.
    assert_eq!(
        store.get_turn("turn").unwrap().unwrap().status,
        TurnStatus::Interrupted
    );

    // Second recovery is idempotent and reports no further turns.
    assert_eq!(store.recover_interrupted().unwrap(), 0);
}

#[test]
fn second_connection_does_not_interrupt_active_task_without_explicit_recovery() {
    let path = TestDb::new("two_connections_task");
    let active = AiStore::open(&path.0).unwrap();
    active.create_conversation("c", "双连接任务").unwrap();
    active.create_turn("c", "turn", "仍在执行").unwrap();
    active
        .save_task(&crashed_running_task("turn", "c"))
        .unwrap();

    // Ordinary GUI maintenance opens another connection but never calls recovery.
    let refresh = AiStore::open(&path.0).unwrap();
    refresh
        .add_memory_candidate("c", "合成记忆", "test")
        .unwrap();
    assert_eq!(refresh.list_memory_candidates(false).unwrap().len(), 1);

    assert_eq!(
        active.get_task("turn").unwrap().unwrap().status,
        TaskStatus::Running
    );
    assert_eq!(
        refresh.get_turn("turn").unwrap().unwrap().status,
        TurnStatus::InProgress
    );
}

#[test]
fn alpha8_and_neon_round_trip_preserves_archive_and_task_history() {
    let path = TestDb::new("reader_compat");
    let archived;
    let task = crashed_running_task("turn", "c");
    {
        let store = AiStore::open(&path.0).unwrap();
        store.create_conversation("c", "合成会话").unwrap();
        store.set_draft("c", "旧草稿").unwrap();
        store.create_turn("c", "turn", "继续").unwrap();
        store.save_task(&task).unwrap();
        archived = store.set_archived("c", true).unwrap();
        assert!(archived.archived_at_ms.is_some());
    }
    let conn = Connection::open(&path.0).unwrap();
    let version = || {
        conn.pragma_query_value(None, "user_version", |r| r.get::<_, i64>(0))
            .unwrap()
    };
    assert_eq!(version(), 4);
    conn.pragma_update(None, "user_version", 5).unwrap();
    {
        let store = AiStore::open(&path.0).unwrap();
        assert_eq!(store.get_conversation("c").unwrap().unwrap(), archived);
        assert_eq!(version(), 4);
    }
    // alpha.8 names columns explicitly and has no knowledge of archive state.
    conn.execute_batch(
        "UPDATE conversations SET draft = '旧版编辑' WHERE id = 'c';
         INSERT INTO conversations(id,title,created_at_ms,updated_at_ms,scope_json,draft)
         VALUES ('d','旧版新增',1,1,'{}','');",
    )
    .unwrap();
    let store = AiStore::open(&path.0).unwrap();
    let c = store.get_conversation("c").unwrap().unwrap();
    assert_eq!(c.draft, "旧版编辑");
    assert_eq!(c.archived_at_ms, archived.archived_at_ms);
    assert!(
        store
            .get_conversation("d")
            .unwrap()
            .unwrap()
            .archived_at_ms
            .is_none()
    );
    assert_eq!(store.get_task("turn").unwrap().unwrap(), task);
    assert_eq!(
        store.get_turn("turn").unwrap().unwrap().status,
        TurnStatus::InProgress
    );
    assert_eq!(version(), 4);
}

#[test]
fn unknown_or_incompatible_version_is_rejected_without_writes() {
    for version in [5, 6, 99] {
        let path = TestDb::new("reject_schema");
        {
            let conn = Connection::open(&path.0).unwrap();
            conn.execute_batch("CREATE TABLE conversations(id TEXT, archived_at_ms TEXT);")
                .unwrap();
            conn.pragma_update(None, "user_version", version).unwrap();
        }
        let before = std::fs::read(&path.0).unwrap();
        assert!(
            matches!(AiStore::open(&path.0), Err(StoreError::UnsupportedSchemaVersion(v)) if v == version)
        );
        assert_eq!(before, std::fs::read(&path.0).unwrap());
    }
}
