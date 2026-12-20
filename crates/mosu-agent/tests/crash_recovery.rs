//! Real process-interruption regression for the Module 3 task pipeline.
//!
//! Unlike a mock "returned an error" test, this actually spawns a child process
//! that starts a multi-step task, completes step 0, marks step 1 in flight, and is
//! then hard-aborted mid-step (equivalent to `kill -9`). The parent then performs
//! the explicit startup recovery, simulates the GUI retry, and proves the resumed
//! run only executes the remaining steps — the finished step is never re-run.
//!
//! Offline and synthetic: no model calls, no real data, temporary SQLite only.

use std::path::PathBuf;
use std::process::Command;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use mosu_agent::{
    StepContext, StepFailure, StepOutcome, TaskExecutor, TaskSpec, build_task, execute_task,
    prepare_resume,
};
use mosu_ai::{AiStore, Scope, TaskStatus, TaskStepStatus};

const CHILD_ENV: &str = "MOSU_CRASH_CHILD_DB";
const TEST_NAME: &str = "crash_child_process_is_recovered_without_rerunning_done_steps";
const GOAL: &str = "统计消息量；分析高频词并给出结论";
const REVISION: &str = "10:1:10:200";

fn scope() -> Scope {
    Scope {
        start_at_ms: Some(100),
        end_at_ms: Some(200),
        ..Scope::default()
    }
}

fn runtime() -> tokio::runtime::Runtime {
    tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .expect("build tokio runtime")
}

struct TempDb(PathBuf);

impl TempDb {
    fn new(label: &str) -> Self {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        Self(std::env::temp_dir().join(format!(
            "mosu_crash_{label}_{}_{nanos}.db",
            std::process::id()
        )))
    }
}

impl Drop for TempDb {
    fn drop(&mut self) {
        for suffix in ["", "-wal", "-shm"] {
            let _ = std::fs::remove_file(format!("{}{suffix}", self.0.display()));
        }
    }
}

/// Executor that completes step 0 and then kills the process while step 1 is in flight.
struct CrashExecutor;

#[async_trait]
impl TaskExecutor for CrashExecutor {
    async fn execute_step(&self, ctx: StepContext) -> Result<StepOutcome, StepFailure> {
        let index = ctx.step.index;
        if index >= 1 {
            // Hard termination without unwinding. `execute_task` has already persisted
            // step 1 as `Doing`, so the durable state matches a real crash.
            std::process::abort();
        }
        Ok(StepOutcome {
            answer: format!("第{index}步合成结果"),
            evidence_ids: vec![format!("ev-{index}")],
            run_id: Some(format!("run-{index}")),
            notices: Vec::new(),
        })
    }
}

/// Deterministic executor for the resumed run; records every executed step index.
struct RecordingExecutor {
    executed: Arc<Mutex<Vec<i64>>>,
}

#[async_trait]
impl TaskExecutor for RecordingExecutor {
    async fn execute_step(&self, ctx: StepContext) -> Result<StepOutcome, StepFailure> {
        let index = ctx.step.index;
        self.executed.lock().unwrap().push(index);
        Ok(StepOutcome {
            answer: format!("第{index}步恢复结果"),
            evidence_ids: vec![format!("ev-{index}")],
            run_id: Some(format!("run-{index}")),
            notices: Vec::new(),
        })
    }
}

/// Runs inside the aborted child process: persist a partially-completed task, then die.
fn run_child(db_path: &str) -> ! {
    let store = AiStore::open(db_path).expect("child open store");
    store
        .create_conversation("crash-conv", "崩溃会话")
        .expect("child create conversation");
    store
        .create_turn("crash-conv", "crash-turn", GOAL)
        .expect("child create turn");
    let mut task = build_task(&TaskSpec {
        id: "crash-turn".to_string(),
        conversation_id: "crash-conv".to_string(),
        turn_id: "crash-turn".to_string(),
        generation: 0,
        goal: GOAL.to_string(),
        scope: scope(),
        data_revision: REVISION.to_string(),
        now_ms: 1_000,
    });
    let mut persist = |snapshot: &mosu_ai::TaskRecord| -> Result<(), String> {
        store.save_task(snapshot).map_err(|error| error.to_string())
    };
    let _ = runtime().block_on(execute_task(&mut task, &CrashExecutor, &mut persist));
    std::process::abort();
}

#[test]
fn crash_child_process_is_recovered_without_rerunning_done_steps() {
    // Child mode: the same test binary is re-invoked with the env var set.
    if let Ok(db_path) = std::env::var(CHILD_ENV) {
        run_child(&db_path);
    }

    let db = TempDb::new("recovery");

    // 1) Run the workload in a child that is hard-killed mid-step.
    let exe = std::env::current_exe().expect("current exe");
    let status = Command::new(&exe)
        .args(["--exact", TEST_NAME, "--nocapture"])
        .env(CHILD_ENV, db.0.as_os_str())
        .status()
        .expect("spawn crash child");
    assert!(
        !status.success(),
        "child must terminate abnormally to simulate a crash, got {status:?}"
    );

    // 2) Restart: the durable state left by the crash is a Running task with step 0
    //    done, step 1 in flight and step 2 untouched.
    let store = AiStore::open(&db.0).expect("parent open store");
    let crashed = store
        .get_task("crash-turn")
        .expect("read crashed task")
        .expect("task persisted before crash");
    assert_eq!(crashed.status, TaskStatus::Running);
    assert_eq!(crashed.steps[0].status, TaskStepStatus::Done);
    assert_eq!(crashed.steps[0].result, "第0步合成结果");
    assert_eq!(crashed.steps[1].status, TaskStepStatus::Doing);
    assert!(
        crashed.checkpoints.iter().any(|c| c.after_step_index == 0),
        "the finished step must have a durable checkpoint before the crash"
    );
    let done_before = crashed
        .steps
        .iter()
        .filter(|step| step.status == TaskStepStatus::Done)
        .count();
    assert_eq!(done_before, 1);

    // 3) Explicit startup recovery flips Running -> Interrupted without losing steps.
    assert_eq!(store.recover_interrupted().unwrap(), 1);
    let mut task = store.get_task("crash-turn").unwrap().unwrap();
    assert_eq!(task.status, TaskStatus::Interrupted);
    assert!(
        task.status.is_resumable(),
        "recovered task must be resumable so the GUI resumes instead of rebuilding it"
    );
    assert_eq!(task.steps[0].status, TaskStepStatus::Done);

    // 4) Simulate the GUI retry gate: a terminal turn can start the next generation
    //    and the owning task is resumable (not rebuilt from scratch).
    let retried = store
        .retry_turn("crash-conv", "crash-turn", task.generation)
        .expect("retry turn");
    assert_eq!(retried.generation, task.generation + 1);
    let resume = store
        .get_task_by_turn("crash-conv", "crash-turn")
        .unwrap()
        .map(|found| found.status.is_resumable())
        .unwrap_or(false);
    assert!(
        resume,
        "GUI must select the resume path, not the rebuild path"
    );

    // 5) prepare_resume re-verifies the boundary and resets only the in-flight step.
    let report = prepare_resume(&mut task, &scope(), REVISION, retried.generation, 2_000);
    assert_eq!(report.done, 1);
    assert_eq!(task.steps[0].status, TaskStepStatus::Done);
    assert_eq!(task.steps[1].status, TaskStepStatus::Todo);

    // 6) Resume execution: only the remaining steps run.
    let executed = Arc::new(Mutex::new(Vec::new()));
    let executor = RecordingExecutor {
        executed: executed.clone(),
    };
    let mut persist = |snapshot: &mosu_ai::TaskRecord| -> Result<(), String> {
        store.save_task(snapshot).map_err(|error| error.to_string())
    };
    let summary = runtime().block_on(execute_task(&mut task, &executor, &mut persist));
    assert_eq!(summary.status, TaskStatus::Completed);
    let log = executed.lock().unwrap().clone();
    assert!(
        !log.contains(&0),
        "already-done step 0 must not run again, executed={log:?}"
    );
    assert_eq!(log, vec![1, 2], "only the remaining steps should execute");

    let delivered = store.get_task("crash-turn").unwrap().unwrap();
    assert_eq!(delivered.status, TaskStatus::Completed);
    assert!(!delivered.delivery.unwrap_or_default().trim().is_empty());
}
