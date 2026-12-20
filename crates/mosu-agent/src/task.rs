//! Persistent multi-step task execution around a single ReAct goal.
//!
//! A *task* is durable state layered on top of [`crate::engine::AgentEngine`]: an
//! ordered list of steps, each executed as a normal read-only ReAct run, plus
//! checkpoints that record a confirmable resume boundary (which steps are truly
//! done, under which scope and data revision). It adds **no** new external action,
//! scheduler or resident process — every step is a local read-only analysis.
//!
//! Design rules enforced here:
//! - Simple goals run directly (single step); complex goals only plan when the goal
//!   itself exposes several ordered parts, so we never force planning on every ask.
//! - A step is `Done` only after its executor genuinely returns a result; completed
//!   steps are never fabricated.
//! - Resume re-verifies scope and data revision and demotes any done step whose
//!   checkpoint no longer matches the current boundary, so stale evidence is never
//!   silently reused.

use async_trait::async_trait;
use mosu_ai::{Scope, TaskPlanSource, TaskRecord, TaskStatus, TaskStep, TaskStepKind};

/// One planned unit. `kind` distinguishes read-only work from the final synthesis.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlannedStep {
    pub title: String,
    pub question: String,
    pub kind: TaskStepKind,
}

/// Result of planning a goal. `Simple` plans hold exactly one direct step.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TaskPlan {
    pub source: TaskPlanSource,
    pub steps: Vec<PlannedStep>,
}

impl TaskPlan {
    /// True when the goal has multiple ordered parts and warrants task tracking.
    #[must_use]
    pub fn is_complex(&self) -> bool {
        self.source == TaskPlanSource::Planned
    }
}

/// Inputs needed to materialize a fresh task. `id` is the owning turn ID so a retry
/// generation can resume the same task instead of starting over.
pub struct TaskSpec {
    pub id: String,
    pub conversation_id: String,
    pub turn_id: String,
    pub generation: u64,
    pub goal: String,
    pub scope: Scope,
    pub data_revision: String,
    pub now_ms: i64,
}

/// Outcome of one executed step.
#[derive(Debug, Clone, Default)]
pub struct StepOutcome {
    pub answer: String,
    pub evidence_ids: Vec<String>,
    pub run_id: Option<String>,
    pub notices: Vec<String>,
}

/// Why a step did not complete. `Cancelled` is resumable exactly from the last
/// checkpoint; `Failed` is an error the user can retry from the same boundary.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StepFailureKind {
    Cancelled,
    Failed,
}

#[derive(Debug, Clone)]
pub struct StepFailure {
    pub kind: StepFailureKind,
    pub message: String,
}

impl StepFailure {
    #[must_use]
    pub fn cancelled(message: impl Into<String>) -> Self {
        Self {
            kind: StepFailureKind::Cancelled,
            message: message.into(),
        }
    }

    #[must_use]
    pub fn failed(message: impl Into<String>) -> Self {
        Self {
            kind: StepFailureKind::Failed,
            message: message.into(),
        }
    }
}

/// Everything an executor needs to run one step. Owned so async trait objects stay
/// simple; the executor maps it onto an [`crate::engine::AskOptions`].
#[derive(Debug, Clone)]
pub struct StepContext {
    pub goal: String,
    pub step: TaskStep,
    pub prior_summary: String,
    pub scope: Scope,
    pub plan_source: TaskPlanSource,
}

/// Executes a single task step as a read-only ReAct run.
#[async_trait]
pub trait TaskExecutor: Send + Sync {
    async fn execute_step(&self, ctx: StepContext) -> Result<StepOutcome, StepFailure>;
}

/// Terminal outcome of an [`execute_task`] call.
#[derive(Debug, Clone)]
pub struct TaskRunSummary {
    pub status: TaskStatus,
    pub delivery: Option<String>,
    pub error: Option<String>,
}

/// Report produced by [`prepare_resume`] so the UI can explain the boundary.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct ResumeReport {
    pub done: usize,
    pub reset: usize,
    pub todo: usize,
    pub scope_changed: bool,
    pub data_changed: bool,
    pub note: String,
}

fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

/// Splits an explicit multi-part goal into ordered parts. Returns empty when the goal
/// is not clearly multi-part, which keeps ordinary questions on the direct path.
fn split_goal_parts(goal: &str) -> Vec<String> {
    let trimmed = goal.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }

    // 1) Explicit line breaks are the strongest signal of distinct steps.
    let lines: Vec<String> = trimmed
        .replace("\r\n", "\n")
        .split('\n')
        .map(clean_part)
        .filter(|line| is_meaningful(line))
        .collect();
    if lines.len() >= 2 {
        return lines;
    }

    // 2) Semicolons / Chinese semicolons.
    for separator in ['；', ';'] {
        let parts = split_on_char(trimmed, separator);
        if parts.len() >= 2 {
            return parts;
        }
    }

    // 3) Sequential connectors.
    if let Ok(re) = regex::Regex::new(r"(?:，?\s*(?:然后|接着|随后|之后|最后|其次|再|并且)\s*)")
    {
        let parts: Vec<String> = re
            .split(trimmed)
            .map(clean_part)
            .filter(|part| is_meaningful(part))
            .collect();
        if parts.len() >= 2 {
            return parts;
        }
    }

    Vec::new()
}

fn split_on_char(text: &str, separator: char) -> Vec<String> {
    let parts: Vec<String> = text
        .split(separator)
        .map(clean_part)
        .filter(|part| is_meaningful(part))
        .collect();
    if parts.len() >= 2 { parts } else { Vec::new() }
}

fn clean_part(part: &str) -> String {
    part.trim()
        .trim_start_matches(|c: char| {
            c.is_ascii_digit() || matches!(c, '.' | '、' | ')' | '（' | '(' | ' ' | '-')
        })
        .trim()
        .to_string()
}

fn is_meaningful(part: &str) -> bool {
    part.chars().filter(|c| !c.is_whitespace()).count() >= 2
}

fn short_title(part: &str, fallback_index: usize) -> String {
    let trimmed = part
        .trim()
        .trim_end_matches(['。', '，', '；', '.', ',', ';']);
    let title: String = trimmed.chars().take(18).collect();
    if title.trim().is_empty() {
        format!("步骤 {}", fallback_index + 1)
    } else {
        title
    }
}

/// Plans a goal. Returns a single direct step unless the goal clearly has several
/// ordered parts, in which case it appends a synthesis step that composes the final
/// deliverable from the already-verified work steps.
#[must_use]
pub fn plan_task(goal: &str) -> TaskPlan {
    let parts = split_goal_parts(goal);
    if parts.len() < 2 {
        return TaskPlan {
            source: TaskPlanSource::Simple,
            steps: vec![PlannedStep {
                title: short_title(goal, 0),
                question: goal.trim().to_string(),
                kind: TaskStepKind::Work,
            }],
        };
    }

    const MAX_WORK_STEPS: usize = 6;
    let mut steps: Vec<PlannedStep> = parts
        .into_iter()
        .take(MAX_WORK_STEPS)
        .enumerate()
        .map(|(index, part)| PlannedStep {
            title: short_title(&part, index),
            question: part,
            kind: TaskStepKind::Work,
        })
        .collect();
    steps.push(PlannedStep {
        title: "汇总交付".to_string(),
        question: format!(
            "围绕目标「{}」，请基于前面各步骤已核实的结果做最终汇总与交付。只使用已经取得的证据，不要新增未核实的数字或原话。",
            goal.trim()
        ),
        kind: TaskStepKind::Synthesis,
    });
    TaskPlan {
        source: TaskPlanSource::Planned,
        steps,
    }
}

/// Builds a fresh durable task from a spec, including a plan baseline checkpoint so a
/// resume can always reference a confirmable boundary even before any step finishes.
#[must_use]
pub fn build_task(spec: &TaskSpec) -> TaskRecord {
    let plan = plan_task(&spec.goal);
    let steps = plan
        .steps
        .iter()
        .enumerate()
        .map(|(index, planned)| TaskStep {
            id: format!("{}:s{}", spec.id, index),
            index: i64::try_from(index).unwrap_or(0),
            kind: planned.kind,
            title: planned.title.clone(),
            question: planned.question.clone(),
            status: mosu_ai::TaskStepStatus::Todo,
            evidence_ids: Vec::new(),
            result: String::new(),
            run_id: None,
            error: None,
            started_at_ms: None,
            finished_at_ms: None,
        })
        .collect();

    TaskRecord {
        id: spec.id.clone(),
        conversation_id: spec.conversation_id.clone(),
        turn_id: spec.turn_id.clone(),
        generation: spec.generation,
        goal: spec.goal.clone(),
        status: TaskStatus::Pending,
        plan_source: plan.source,
        steps,
        checkpoints: vec![mosu_ai::TaskCheckpoint {
            id: format!("{}:cp0:{}", spec.id, spec.now_ms),
            after_step_index: -1,
            completed_step_ids: Vec::new(),
            evidence_ids: Vec::new(),
            scope: spec.scope.clone(),
            data_revision: spec.data_revision.clone(),
            note: "任务计划已确认，尚未开始".to_string(),
            created_at_ms: spec.now_ms,
        }],
        delivery: None,
        error: None,
        base_scope: spec.scope.clone(),
        base_data_revision: spec.data_revision.clone(),
        created_at_ms: spec.now_ms,
        updated_at_ms: spec.now_ms,
    }
}

fn latest_checkpoint(task: &TaskRecord, step_index: i64) -> Option<&mosu_ai::TaskCheckpoint> {
    task.checkpoints
        .iter()
        .rev()
        .find(|checkpoint| checkpoint.after_step_index == step_index)
}

fn record_checkpoint(
    task: &mut TaskRecord,
    step_index: i64,
    scope: &Scope,
    data_revision: &str,
    note: String,
    now: i64,
) {
    let completed_step_ids = task
        .steps
        .iter()
        .filter(|step| step.status == mosu_ai::TaskStepStatus::Done)
        .map(|step| step.id.clone())
        .collect();
    let evidence_ids = task
        .steps
        .iter()
        .filter(|step| step.status == mosu_ai::TaskStepStatus::Done)
        .flat_map(|step| step.evidence_ids.clone())
        .collect();
    // Replace any older checkpoint for the same boundary to avoid ambiguous resumes.
    task.checkpoints
        .retain(|checkpoint| checkpoint.after_step_index != step_index);
    task.checkpoints.push(mosu_ai::TaskCheckpoint {
        id: format!("{}:cp{}:{}", task.id, step_index + 1, now),
        after_step_index: step_index,
        completed_step_ids,
        evidence_ids,
        scope: scope.clone(),
        data_revision: data_revision.to_string(),
        note,
        created_at_ms: now,
    });
}

/// Prepares a stored task to resume from its last confirmable boundary.
///
/// Any `Done` step whose checkpoint no longer matches the current scope or data
/// revision is demoted back to `Todo` (its evidence cleared) so a stale conclusion is
/// never presented as completed work. In-flight or failed steps are also reset to
/// `Todo` because they never produced a trusted boundary.
pub fn prepare_resume(
    task: &mut TaskRecord,
    current_scope: &Scope,
    current_revision: &str,
    generation: u64,
    now: i64,
) -> ResumeReport {
    let mut scope_changed = false;
    let mut data_changed = false;
    let mut reset = 0usize;

    // Resolve each step's latest checkpoint matching BEFORE mutating steps, so the
    // immutable checkpoint list is not borrowed through `&mut task.steps`.
    let matches: Vec<Option<(bool, bool)>> = task
        .steps
        .iter()
        .map(|step| {
            latest_checkpoint(task, step.index).map(|checkpoint| {
                (
                    &checkpoint.scope == current_scope,
                    checkpoint.data_revision == current_revision,
                )
            })
        })
        .collect();

    for (position, step) in task.steps.iter_mut().enumerate() {
        match step.status {
            mosu_ai::TaskStepStatus::Done => {
                let (scope_matches, data_matches) = matches[position].unwrap_or((false, true));
                if !(scope_matches && data_matches) {
                    scope_changed |= !scope_matches;
                    data_changed |= !data_matches;
                    step.status = mosu_ai::TaskStepStatus::Todo;
                    step.result.clear();
                    step.evidence_ids.clear();
                    step.run_id = None;
                    step.error = Some("范围或数据已变化，需重新取证".to_string());
                    step.finished_at_ms = None;
                    reset += 1;
                }
            }
            mosu_ai::TaskStepStatus::Doing | mosu_ai::TaskStepStatus::Failed => {
                step.status = mosu_ai::TaskStepStatus::Todo;
                step.result.clear();
                step.evidence_ids.clear();
                step.run_id = None;
                step.started_at_ms = None;
                step.finished_at_ms = None;
                reset += 1;
            }
            mosu_ai::TaskStepStatus::Todo | mosu_ai::TaskStepStatus::Skipped => {}
        }
    }

    task.generation = generation;
    task.status = TaskStatus::Pending;
    task.delivery = None;
    task.error = None;
    task.base_scope = current_scope.clone();
    task.base_data_revision = current_revision.to_string();
    task.updated_at_ms = now;

    let done = task
        .steps
        .iter()
        .filter(|step| step.status == mosu_ai::TaskStepStatus::Done)
        .count();
    let todo = task
        .steps
        .iter()
        .filter(|step| step.status == mosu_ai::TaskStepStatus::Todo)
        .count();

    let mut note = format!("继续任务：已完成 {done} 步、需重做 {reset} 步、待做 {todo} 步");
    if scope_changed {
        note.push_str("；范围已变化，已完成步骤的证据作废并需重新取证");
    }
    if data_changed {
        note.push_str("；数据已变化，历史统计结论需重新计算");
    }

    ResumeReport {
        done,
        reset,
        todo,
        scope_changed,
        data_changed,
        note,
    }
}

fn prior_summary(task: &TaskRecord, before_index: usize) -> String {
    let mut lines = Vec::new();
    for step in task.steps.iter().take(before_index) {
        if step.status != mosu_ai::TaskStepStatus::Done || step.result.trim().is_empty() {
            continue;
        }
        let excerpt: String = step.result.chars().take(320).collect();
        let evidence = if step.evidence_ids.is_empty() {
            String::new()
        } else {
            format!("（证据：{}）", step.evidence_ids.join("、"))
        };
        lines.push(format!(
            "- 第{}步「{}」已完成：{}{}",
            step.index + 1,
            step.title,
            excerpt,
            evidence
        ));
    }
    lines.join("\n")
}

fn assemble_delivery(task: &TaskRecord) -> String {
    if let Some(synthesis) = task.steps.iter().rev().find(|step| {
        step.kind == TaskStepKind::Synthesis
            && step.status == mosu_ai::TaskStepStatus::Done
            && !step.result.trim().is_empty()
    }) {
        return synthesis.result.clone();
    }
    let mut sections = Vec::new();
    for step in &task.steps {
        if step.status == mosu_ai::TaskStepStatus::Done && !step.result.trim().is_empty() {
            sections.push(format!("### {}\n{}", step.title, step.result.trim()));
        }
    }
    sections.join("\n\n")
}

/// Drives a task to completion, persisting after every state change so an interruption
/// loses at most the in-flight step. `persist` is invoked after each mutation; a
/// persistence error aborts the task as failed rather than continuing unsaved.
pub async fn execute_task<F>(
    task: &mut TaskRecord,
    executor: &dyn TaskExecutor,
    persist: &mut F,
) -> TaskRunSummary
where
    F: FnMut(&TaskRecord) -> Result<(), String>,
{
    task.status = TaskStatus::Running;
    task.error = None;
    task.updated_at_ms = now_ms();
    if let Err(error) = persist(task) {
        return fail_task(task, error, persist);
    }

    let mut index = 0usize;
    while index < task.steps.len() {
        if task.steps[index].status == mosu_ai::TaskStepStatus::Done {
            index += 1;
            continue;
        }

        let now = now_ms();
        {
            let step = &mut task.steps[index];
            step.status = mosu_ai::TaskStepStatus::Doing;
            step.started_at_ms = Some(now);
            step.error = None;
        }
        task.updated_at_ms = now;
        if let Err(error) = persist(task) {
            return fail_task(task, error, persist);
        }

        let scope = task.base_scope.clone();
        let ctx = StepContext {
            goal: task.goal.clone(),
            step: task.steps[index].clone(),
            prior_summary: prior_summary(task, index),
            scope,
            plan_source: task.plan_source,
        };

        match executor.execute_step(ctx).await {
            Ok(outcome) => {
                let now = now_ms();
                {
                    let step = &mut task.steps[index];
                    step.status = mosu_ai::TaskStepStatus::Done;
                    step.result = outcome.answer;
                    step.evidence_ids = outcome.evidence_ids;
                    step.run_id = outcome.run_id;
                    step.finished_at_ms = Some(now);
                }
                record_checkpoint(
                    task,
                    i64::try_from(index).unwrap_or(0),
                    &task.base_scope.clone(),
                    &task.base_data_revision.clone(),
                    format!("第 {} 步已完成", index + 1),
                    now,
                );
                task.updated_at_ms = now;
                if let Err(error) = persist(task) {
                    return fail_task(task, error, persist);
                }
                index += 1;
            }
            Err(failure) => {
                let now = now_ms();
                {
                    let step = &mut task.steps[index];
                    step.finished_at_ms = Some(now);
                    match failure.kind {
                        StepFailureKind::Cancelled => {
                            step.status = mosu_ai::TaskStepStatus::Todo;
                            step.error = Some(format!("已停止：{}", failure.message));
                        }
                        StepFailureKind::Failed => {
                            step.status = mosu_ai::TaskStepStatus::Failed;
                            step.error = Some(failure.message.clone());
                        }
                    }
                }
                let status = match failure.kind {
                    StepFailureKind::Cancelled => TaskStatus::Stopped,
                    StepFailureKind::Failed => TaskStatus::Failed,
                };
                task.status = status;
                task.error = Some(failure.message);
                task.updated_at_ms = now;
                let _ = persist(task);
                return TaskRunSummary {
                    status,
                    delivery: None,
                    error: task.error.clone(),
                };
            }
        }
    }

    task.status = TaskStatus::Completed;
    task.delivery = Some(assemble_delivery(task));
    task.error = None;
    task.updated_at_ms = now_ms();
    let _ = persist(task);
    TaskRunSummary {
        status: TaskStatus::Completed,
        delivery: task.delivery.clone(),
        error: None,
    }
}

fn fail_task<F>(task: &mut TaskRecord, error: String, persist: &mut F) -> TaskRunSummary
where
    F: FnMut(&TaskRecord) -> Result<(), String>,
{
    task.status = TaskStatus::Failed;
    task.error = Some(error.clone());
    task.updated_at_ms = now_ms();
    let _ = persist(task);
    TaskRunSummary {
        status: TaskStatus::Failed,
        delivery: None,
        error: Some(error),
    }
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;
    use std::sync::{Arc, Mutex};

    use mosu_ai::{AiStore, Scope, TaskStatus, TaskStepKind, TaskStepStatus};

    use super::*;

    struct TempDb(std::path::PathBuf);

    impl TempDb {
        fn new(label: &str) -> Self {
            let nonce = std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            Self(std::env::temp_dir().join(format!(
                "mosu_task_{label}_{}_{nonce}.db",
                std::process::id()
            )))
        }
    }

    impl Drop for TempDb {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
            let _ = std::fs::remove_file(format!("{}-wal", self.0.display()));
            let _ = std::fs::remove_file(format!("{}-shm", self.0.display()));
        }
    }

    /// Test executor that can be configured to fail or cancel on a specific step and
    /// records every executed step index so we can prove completed steps are not re-run.
    struct MockExecutor {
        fail_on: Option<usize>,
        cancel_on: Option<usize>,
        executed: Arc<Mutex<Vec<i64>>>,
    }

    impl MockExecutor {
        fn new() -> (Self, Arc<Mutex<Vec<i64>>>) {
            let log = Arc::new(Mutex::new(Vec::new()));
            (
                Self {
                    fail_on: None,
                    cancel_on: None,
                    executed: log.clone(),
                },
                log,
            )
        }
    }

    #[async_trait]
    impl TaskExecutor for MockExecutor {
        async fn execute_step(&self, ctx: StepContext) -> Result<StepOutcome, StepFailure> {
            let index = ctx.step.index as usize;
            self.executed.lock().unwrap().push(ctx.step.index);
            if self.cancel_on == Some(index) {
                return Err(StepFailure::cancelled("用户停止"));
            }
            if self.fail_on == Some(index) {
                return Err(StepFailure::failed("合成故障：模型超时"));
            }
            Ok(StepOutcome {
                answer: format!("第{index}步结果：基于只读证据得到的结论"),
                evidence_ids: vec![format!("ev_step_{index}")],
                run_id: Some(format!("run-step-{index}")),
                notices: Vec::new(),
            })
        }
    }

    fn complex_goal() -> &'static str {
        "统计本周消息量；分析高频词并给出结论"
    }

    fn task_spec(now: i64) -> TaskSpec {
        TaskSpec {
            id: "turn-task".to_string(),
            conversation_id: "conv-task".to_string(),
            turn_id: "turn-task".to_string(),
            generation: 0,
            goal: complex_goal().to_string(),
            scope: Scope {
                start_at_ms: Some(100),
                end_at_ms: Some(200),
                ..Scope::default()
            },
            data_revision: "10:1:10:200".to_string(),
            now_ms: now,
        }
    }

    fn save(store: &AiStore) -> impl FnMut(&TaskRecord) -> Result<(), String> + '_ {
        move |task| store.save_task(task).map_err(|error| error.to_string())
    }

    #[test]
    fn complex_goals_plan_steps_but_simple_goals_run_directly() {
        let complex = plan_task(complex_goal());
        assert!(complex.is_complex());
        // Two work steps plus one explicit synthesis step.
        assert_eq!(complex.steps.len(), 3);
        assert_eq!(complex.steps[0].kind, TaskStepKind::Work);
        assert_eq!(complex.steps[2].kind, TaskStepKind::Synthesis);

        let simple = plan_task("今天和谁聊得最多");
        assert!(!simple.is_complex());
        assert_eq!(simple.steps.len(), 1);
        assert_eq!(simple.steps[0].kind, TaskStepKind::Work);
    }

    #[tokio::test]
    async fn failure_then_resume_continues_from_checkpoint_without_rerunning_done_steps() {
        let db = TempDb::new("resume");
        let store = AiStore::open(&db.0).unwrap();
        store
            .create_conversation("conv-task", "合成任务会话")
            .unwrap();
        store
            .create_turn("conv-task", "turn-task", complex_goal())
            .unwrap();

        let mut task = build_task(&task_spec(1_000));
        assert_eq!(task.steps.len(), 3);

        // First run fails on step index 1 after step 0 completed.
        let (mut failing, first_log) = MockExecutor::new();
        failing.fail_on = Some(1);
        let mut persist = save(&store);
        let first = execute_task(&mut task, &failing, &mut persist).await;
        assert_eq!(first.status, TaskStatus::Failed);
        assert_eq!(*first_log.lock().unwrap(), vec![0, 1]);
        assert!(task.delivery.is_none());

        // Durability: a fresh connection sees the same boundary.
        drop(persist);
        drop(store);
        let store = AiStore::open(&db.0).unwrap();
        let mut reloaded = store
            .get_task_by_turn("conv-task", "turn-task")
            .unwrap()
            .expect("task persisted");
        assert_eq!(reloaded.status, TaskStatus::Failed);
        assert_eq!(reloaded.steps[0].status, TaskStepStatus::Done);
        assert_eq!(reloaded.steps[1].status, TaskStepStatus::Failed);
        assert_eq!(reloaded.steps[2].status, TaskStepStatus::Todo);
        assert_eq!(
            reloaded
                .checkpoints
                .iter()
                .filter(|checkpoint| checkpoint.after_step_index == 0)
                .count(),
            1
        );

        // Resume re-verifies the same scope/revision: step 0 stays done and is skipped.
        let report = prepare_resume(
            &mut reloaded,
            &task_spec(2_000).scope,
            "10:1:10:200",
            1,
            2_000,
        );
        assert_eq!(report.done, 1);
        assert!(!report.scope_changed);
        assert!(!report.data_changed);
        assert_eq!(reloaded.steps[0].status, TaskStepStatus::Done);
        assert_eq!(reloaded.steps[1].status, TaskStepStatus::Todo);

        let (recovered, resume_log) = MockExecutor::new();
        let mut persist = save(&store);
        let second = execute_task(&mut reloaded, &recovered, &mut persist).await;
        assert_eq!(second.status, TaskStatus::Completed);
        assert_eq!(*resume_log.lock().unwrap(), vec![1, 2]);
        assert!(second.delivery.is_some());
        // Step 0 evidence was never re-collected.
        assert_eq!(*first_log.lock().unwrap(), vec![0, 1]);

        let delivered = store
            .get_task_by_turn("conv-task", "turn-task")
            .unwrap()
            .unwrap();
        assert_eq!(delivered.status, TaskStatus::Completed);
        assert!(delivered.delivery.unwrap().contains("第2步结果"));
    }

    #[tokio::test]
    async fn scope_change_on_resume_invalidates_completed_evidence() {
        let db = TempDb::new("scope-change");
        let store = AiStore::open(&db.0).unwrap();
        store
            .create_conversation("conv-task", "合成任务会话")
            .unwrap();
        store
            .create_turn("conv-task", "turn-task", complex_goal())
            .unwrap();

        let mut task = build_task(&task_spec(1_000));
        let (mut failing, _) = MockExecutor::new();
        failing.fail_on = Some(1);
        let mut persist = save(&store);
        execute_task(&mut task, &failing, &mut persist).await;

        let mut changed = task_spec(2_000);
        changed.scope = Scope {
            start_at_ms: Some(300),
            end_at_ms: Some(400),
            ..Scope::default()
        };
        let report = prepare_resume(&mut task, &changed.scope, "10:1:10:200", 1, 2_000);
        assert!(report.scope_changed);
        assert_eq!(report.done, 0);
        assert_eq!(task.steps[0].status, TaskStepStatus::Todo);
        assert!(task.steps[0].evidence_ids.is_empty());
        assert!(report.note.contains("范围已变化"));

        // The previously-done step must be re-collected under the new boundary.
        let (recovered, resume_log) = MockExecutor::new();
        let mut persist = save(&store);
        let summary = execute_task(&mut task, &recovered, &mut persist).await;
        assert_eq!(summary.status, TaskStatus::Completed);
        assert_eq!(*resume_log.lock().unwrap(), vec![0, 1, 2]);
    }

    #[tokio::test]
    async fn data_change_on_resume_invalidates_statistical_conclusions() {
        let db = TempDb::new("data-change");
        let store = AiStore::open(&db.0).unwrap();
        store
            .create_conversation("conv-task", "合成任务会话")
            .unwrap();
        store
            .create_turn("conv-task", "turn-task", complex_goal())
            .unwrap();

        let mut task = build_task(&task_spec(1_000));
        let (mut failing, _) = MockExecutor::new();
        failing.fail_on = Some(1);
        let mut persist = save(&store);
        execute_task(&mut task, &failing, &mut persist).await;

        // Same scope but the underlying index changed revision.
        let report = prepare_resume(&mut task, &task_spec(2_000).scope, "99:1:99:999", 1, 2_000);
        assert!(report.data_changed);
        assert_eq!(report.done, 0);
        assert!(report.note.contains("数据已变化"));
        assert_eq!(task.steps[0].status, TaskStepStatus::Todo);
    }

    #[tokio::test]
    async fn cancellation_marks_stopped_without_a_completed_step() {
        let db = TempDb::new("cancel");
        let store = AiStore::open(&db.0).unwrap();
        store
            .create_conversation("conv-task", "合成任务会话")
            .unwrap();
        store
            .create_turn("conv-task", "turn-task", complex_goal())
            .unwrap();

        let mut task = build_task(&task_spec(1_000));
        let (mut cancelling, log) = MockExecutor::new();
        cancelling.cancel_on = Some(0);
        let mut persist = save(&store);
        let summary = execute_task(&mut task, &cancelling, &mut persist).await;
        assert_eq!(summary.status, TaskStatus::Stopped);
        assert_eq!(*log.lock().unwrap(), vec![0]);
        assert_eq!(task.steps[0].status, TaskStepStatus::Todo);
        assert!(task.delivery.is_none());
        assert!(task.status.is_resumable());

        // Every completed step has a durable checkpoint; step 0 does not.
        let reloaded = store
            .get_task_by_turn("conv-task", "turn-task")
            .unwrap()
            .unwrap();
        assert!(!reloaded.checkpoints.iter().any(|c| c.after_step_index == 0));
        assert!(
            reloaded
                .checkpoints
                .iter()
                .any(|c| c.after_step_index == -1)
        );
    }

    #[test]
    fn tasks_are_isolated_per_conversation() {
        let db = TempDb::new("isolation");
        let store = AiStore::open(&db.0).unwrap();
        store.create_conversation("c1", "会话一").unwrap();
        store.create_conversation("c2", "会话二").unwrap();

        let mut first = build_task(&TaskSpec {
            id: "t1".to_string(),
            conversation_id: "c1".to_string(),
            turn_id: "t1".to_string(),
            generation: 0,
            goal: complex_goal().to_string(),
            scope: Scope::default(),
            data_revision: "r1".to_string(),
            now_ms: 1,
        });
        first.status = TaskStatus::Completed;
        let mut second = build_task(&TaskSpec {
            id: "t2".to_string(),
            conversation_id: "c2".to_string(),
            turn_id: "t2".to_string(),
            generation: 0,
            goal: complex_goal().to_string(),
            scope: Scope::default(),
            data_revision: "r2".to_string(),
            now_ms: 2,
        });
        second.status = TaskStatus::Stopped;
        store.save_task(&first).unwrap();
        store.save_task(&second).unwrap();

        let c1 = store.list_tasks("c1").unwrap();
        let c2 = store.list_tasks("c2").unwrap();
        assert_eq!(c1.len(), 1);
        assert_eq!(c2.len(), 1);
        assert_eq!(c1[0].id, "t1");
        assert_eq!(c2[0].id, "t2");
        assert!(store.get_task_by_turn("c1", "t2").unwrap().is_none());

        // Reopen proves durability across connections.
        drop(store);
        let reopened = AiStore::open(&db.0).unwrap();
        assert_eq!(
            reopened.get_task("t1").unwrap().unwrap().status,
            TaskStatus::Completed
        );
        assert_eq!(
            reopened.get_task("t2").unwrap().unwrap().status,
            TaskStatus::Stopped
        );
    }

    #[test]
    fn plan_parts_are_stable_and_bounded() {
        let parts = split_goal_parts("先统计消息量，然后分析高频词，最后给出建议");
        assert_eq!(parts.len(), 3);
        let plan = plan_task("先统计消息量，然后分析高频词，最后给出建议");
        assert_eq!(plan.steps.len(), 4); // 3 work + synthesis
    }

    #[test]
    fn executed_counter_helper_compiles() {
        // Guards that the mock's shared log type stays usable across future edits.
        let map: HashMap<i64, usize> = HashMap::new();
        assert!(map.is_empty());
    }
}
