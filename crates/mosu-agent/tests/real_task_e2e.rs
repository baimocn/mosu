//! Real-model end-to-end coverage for the Module 3 multi-step task pipeline.
//!
//! This test is `#[ignore]` by default so normal `cargo test` never touches the
//! network. It may only be run against the isolated local gateway described by
//! `/tmp/mosu-im-testhome/config.json` (synthetic index + synthetic ai.db). It
//! never prints the API key; only endpoint/model/scenario/results are surfaced.
//!
//! Run with:
//!   cargo test -p mosu-agent --test real_task_e2e -- --ignored --nocapture

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mosu_agent::{
    AgentEngine, AgentToolBox, AskOptions, OpenAiAgentLlm, StepContext, StepFailure, StepOutcome,
    TaskExecutor, TaskSpec, build_task, execute_task, prepare_resume,
};
use mosu_ai::{AiStore, Scope, TaskStatus, TaskStepStatus};
use mosu_index::{open_and_init, revision_of};
use serde_json::Value;

static TEST_ID: AtomicU64 = AtomicU64::new(0);

struct TempFile(PathBuf);

impl TempFile {
    fn new(label: &str) -> Self {
        Self(std::env::temp_dir().join(format!(
            "mosu_real_task_{label}_{}_{}.db",
            std::process::id(),
            TEST_ID.fetch_add(1, Ordering::Relaxed)
        )))
    }
}

impl Drop for TempFile {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

struct RealExecutor {
    engine: Arc<AgentEngine>,
    scope: Scope,
    executed: Arc<Mutex<Vec<i64>>>,
    fault_on: Option<i64>,
}

#[async_trait]
impl TaskExecutor for RealExecutor {
    async fn execute_step(&self, ctx: StepContext) -> Result<StepOutcome, StepFailure> {
        let index = ctx.step.index;
        if let Ok(mut log) = self.executed.lock() {
            log.push(index);
        }
        if self.fault_on == Some(index) {
            // Deterministic fault injection: fail this step before any model call so
            // the recovery path is exercised against real model calls for the rest.
            return Err(StepFailure::failed(format!("注入失败：第 {index} 步")));
        }
        let mut question = String::new();
        question.push_str(&format!("（任务目标：{}）\n", ctx.goal.trim()));
        question.push_str(ctx.step.question.trim());
        if !ctx.prior_summary.trim().is_empty() {
            question.push_str("\n\n前序步骤已核实结果（仅作线索，结论仍需自行取证）：\n");
            question.push_str(ctx.prior_summary.trim());
        }
        let record = self
            .engine
            .ask(
                &question,
                AskOptions {
                    scope: Some(self.scope.clone()),
                    persist: false,
                    source: "real-task-e2e".to_string(),
                    ..AskOptions::default()
                },
            )
            .await
            .map_err(|error| StepFailure::failed(format!("模型调用失败: {error}")))?;
        match record.status {
            mosu_agent::RunStatus::Completed => Ok(StepOutcome {
                answer: record.answer,
                evidence_ids: record.evidence.iter().map(|item| item.id.clone()).collect(),
                run_id: Some(record.id),
                notices: record.context_notices,
            }),
            mosu_agent::RunStatus::Cancelled => Err(StepFailure::cancelled("真实链路被取消")),
            mosu_agent::RunStatus::Failed => Err(StepFailure::failed(
                record.error.unwrap_or_else(|| "真实链路失败".to_string()),
            )),
        }
    }
}

fn read_isolated_config() -> Option<(String, String, String)> {
    let path = Path::new("/tmp/mosu-im-testhome/config.json");
    let text = std::fs::read_to_string(path).ok()?;
    let value: Value = serde_json::from_str(&text).ok()?;
    let llm = value.get("llm")?;
    let base_url = llm.get("base_url")?.as_str()?.to_string();
    let api_key = llm.get("api_key")?.as_str()?.to_string();
    let model = llm.get("model")?.as_str()?.to_string();
    if base_url.is_empty() || api_key.is_empty() || model.is_empty() {
        return None;
    }
    Some((base_url, api_key, model))
}

fn seed_index(path: &Path) {
    let conn = open_and_init(path).unwrap();
    for (session, offset) in [("project-a", 100_i64), ("project-b", 1000_i64)] {
        for i in 0..20_i64 {
            let content = format!("{session} 合成消息第 {i} 条，讨论项目进度与分工");
            conn.execute(
                &format!(
                    "INSERT INTO unified_messages(source, id, session_id, kind, timestamp_ms, is_self, sender_id, sender_name, content, raw_type) VALUES ('wechat', '{session}-{i}', '{session}', 'text', {}, 0, 'synthetic', '合成联系人', '{content}', 0)",
                    offset + i
                ),
                [],
            )
            .unwrap();
        }
    }
}

#[tokio::test(flavor = "multi_thread", worker_threads = 2)]
#[ignore = "hits the real local gateway; run explicitly with --ignored"]
async fn multi_step_task_completes_and_resumes_without_rerunning_done_steps() {
    let Some((base_url, api_key, model)) = read_isolated_config() else {
        eprintln!("跳过：隔离配置 /tmp/mosu-im-testhome/config.json 缺失或 api_key 为空");
        return;
    };
    eprintln!("端点 {base_url} · 模型 {model} · 场景 多步任务恢复");

    let index = TempFile::new("index");
    seed_index(&index.0);
    let ai_db = TempFile::new("ai");
    let store = AiStore::open(&ai_db.0).unwrap();
    store
        .create_conversation("real-conv", "真实合成会话")
        .unwrap();
    let revision = revision_of(&open_and_init(&index.0).unwrap()).unwrap();

    let toolbox = Arc::new(AgentToolBox::open(&index.0).unwrap());
    let llm = Arc::new(OpenAiAgentLlm::new(&base_url, &api_key, &model));
    let engine = Arc::new(AgentEngine::new(toolbox, llm));
    let scope = Scope::default();

    let goal = "先统计 project-a 会话的消息数量，再统计 project-b 会话的消息数量，最后用两句话总结两个会话的规模差异。";
    let now = chrono::Utc::now().timestamp_millis();
    let mut task = build_task(&TaskSpec {
        id: "real-turn-1".to_string(),
        conversation_id: "real-conv".to_string(),
        turn_id: "real-turn-1".to_string(),
        generation: 0,
        goal: goal.to_string(),
        scope: scope.clone(),
        data_revision: revision.clone(),
        now_ms: now,
    });
    assert!(task.steps.len() >= 2, "多部分目标应拆成多步");
    let total = task.steps.len();

    // Pass 1: inject a failure at step index 1 so only step 0 completes for real.
    let executed_first = Arc::new(Mutex::new(Vec::new()));
    let executor1 = RealExecutor {
        engine: engine.clone(),
        scope: scope.clone(),
        executed: executed_first.clone(),
        fault_on: Some(1),
    };
    let mut persist = |snapshot: &mosu_ai::TaskRecord| -> Result<(), String> {
        store.save_task(snapshot).map_err(|error| error.to_string())
    };
    let summary1 = execute_task(&mut task, &executor1, &mut persist).await;
    assert_eq!(
        summary1.status,
        TaskStatus::Failed,
        "注入失败后任务应为失败"
    );
    let done_after_first = task
        .steps
        .iter()
        .filter(|step| step.status == TaskStepStatus::Done)
        .count();
    eprintln!(
        "第一轮：状态={:?} 已完成={done_after_first}/{total} 已执行步={:?}",
        summary1.status,
        *executed_first.lock().unwrap()
    );
    assert!(done_after_first >= 1, "第一轮至少应真实完成一步");

    // Reload from durable store (simulated restart) and resume from the boundary.
    let mut recovered = store
        .get_task("real-turn-1")
        .unwrap()
        .expect("任务应已持久化");
    let report = prepare_resume(
        &mut recovered,
        &scope,
        &revision,
        1,
        chrono::Utc::now().timestamp_millis(),
    );
    eprintln!("恢复报告：{}", report.note);

    let executed_second = Arc::new(Mutex::new(Vec::new()));
    let executor2 = RealExecutor {
        engine: engine.clone(),
        scope: scope.clone(),
        executed: executed_second.clone(),
        fault_on: None,
    };
    let mut persist2 = |snapshot: &mosu_ai::TaskRecord| -> Result<(), String> {
        store.save_task(snapshot).map_err(|error| error.to_string())
    };
    let summary2 = execute_task(&mut recovered, &executor2, &mut persist2).await;

    let reran_done = executed_second.lock().unwrap().contains(&0);
    eprintln!(
        "第二轮：状态={:?} 已执行步={:?} 交付长度={}",
        summary2.status,
        *executed_second.lock().unwrap(),
        summary2.delivery.as_deref().map(str::len).unwrap_or(0)
    );

    assert!(!reran_done, "已完成的第 0 步不得在恢复时重跑");
    assert_eq!(summary2.status, TaskStatus::Completed, "恢复后任务应完成");
    let delivery = summary2.delivery.unwrap_or_default();
    assert!(!delivery.trim().is_empty(), "应产出非空交付结果");
    let done_final = recovered
        .steps
        .iter()
        .filter(|step| step.status == TaskStepStatus::Done)
        .count();
    assert_eq!(done_final, total, "所有步骤最终都应完成");
    eprintln!(
        "交付摘要（去敏，前 120 字）：{}",
        delivery.chars().take(120).collect::<String>()
    );
}
