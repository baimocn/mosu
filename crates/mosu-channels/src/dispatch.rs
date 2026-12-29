//! Local `127.0.0.1` dispatch coordinator & lightweight HTTP/1.1 NDJSON server
//! (`mosu-channels::dispatch`).
//!
//! Features:
//! - [`verify_token_ct`]: constant-time bearer token verification via `subtle::ConstantTimeEq`.
//! - [`DispatchCoordinator`]: `Idle` / `Running` state machine supporting `send` (reject when busy),
//!   `queue` (FIFO backlog auto-drained after current run), `steer` (inject supplemental guidance
//!   into the active run), `stop` (cooperative cancellation via [`CancellationHandle`]),
//!   `tail` (latest conclusions), and `subscribe(since)` (NDJSON event stream).
//! - [`DispatchServer`]: lightweight `tokio::net::TcpListener` HTTP/1.1 server bound strictly to
//!   `127.0.0.1` serving `/health`, `/dispatch/send`, `/dispatch/queue`, `/dispatch/steer`,
//!   `/dispatch/stop`, `/dispatch/tail`, and `/dispatch/stream?since=N`.

use std::collections::{HashMap, VecDeque};
use std::net::{Ipv4Addr, SocketAddr};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;
use chrono::Utc;
use mosu_agent::{AgentEngine, AgentEvent, AskOptions, CancellationHandle, LlmMessage, RunStatus};
use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use subtle::ConstantTimeEq;
use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{Notify, watch};

use crate::journal::{DispatchEventKind, DispatchJournal, DispatchSubscription};

/// Maximum HTTP request body size (1 MiB).
pub const MAX_REQUEST_BODY_BYTES: usize = 1024 * 1024;
/// Maximum HTTP header lines accepted per connection.
const MAX_HEADER_LINES: usize = 64;
/// Maximum completed tail entries retained in memory.
const MAX_TAIL_ENTRIES: usize = 100;

static DISPATCH_RUN_SEQ: AtomicU64 = AtomicU64::new(1);

/// Constant-time token comparison using [`subtle::ConstantTimeEq`].
///
/// Empty tokens never match.
#[must_use]
pub fn verify_token_ct(expected: &str, provided: &str) -> bool {
    if expected.is_empty() || provided.is_empty() {
        return false;
    }
    expected.as_bytes().ct_eq(provided.as_bytes()).into()
}

/// Structured error returned by [`DispatchCoordinator`] and HTTP endpoints.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchError {
    pub code: String,
    pub message: String,
}

impl DispatchError {
    #[must_use]
    pub fn new(code: impl Into<String>, message: impl Into<String>) -> Self {
        Self {
            code: code.into(),
            message: message.into(),
        }
    }

    #[must_use]
    pub fn busy(message: impl Into<String>) -> Self {
        Self::new("BUSY", message)
    }

    #[must_use]
    pub fn unauthorized(message: impl Into<String>) -> Self {
        Self::new("UNAUTHORIZED", message)
    }

    #[must_use]
    pub fn invalid_request(message: impl Into<String>) -> Self {
        Self::new("INVALID_REQUEST", message)
    }

    #[must_use]
    pub fn not_found(message: impl Into<String>) -> Self {
        Self::new("NOT_FOUND", message)
    }

    #[must_use]
    pub fn not_cancellable(message: impl Into<String>) -> Self {
        Self::new("NOT_CANCELLABLE", message)
    }

    #[must_use]
    pub fn internal(message: impl Into<String>) -> Self {
        Self::new("INTERNAL_ERROR", message)
    }

    #[must_use]
    pub fn http_status(&self) -> (u16, &'static str) {
        match self.code.as_str() {
            "UNAUTHORIZED" => (401, "Unauthorized"),
            "BUSY" => (409, "Conflict"),
            "NOT_FOUND" | "NOT_CANCELLABLE" => (404, "Not Found"),
            "TOO_LARGE" => (413, "Payload Too Large"),
            "INVALID_REQUEST" | "INVALID_JSON" => (400, "Bad Request"),
            _ => (500, "Internal Server Error"),
        }
    }
}

impl std::fmt::Display for DispatchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.code, self.message)
    }
}

impl std::error::Error for DispatchError {}

/// High-level state of [`DispatchCoordinator`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum CoordinatorState {
    Idle,
    Running { run_id: String },
}

/// Status snapshot returned by [`DispatchCoordinator::status`] and `/health`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CoordinatorStatus {
    pub state: CoordinatorState,
    pub queue_len: usize,
    pub last_seq: u64,
    pub completed_runs: usize,
}

/// Response returned when `send` or `queue` accepts a task.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DispatchAccepted {
    pub run_id: String,
    /// `"running"` or `"queued"`.
    pub status: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub queue_position: Option<usize>,
}

/// Response returned when `steer` injects guidance into the active run.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SteerAccepted {
    pub run_id: String,
    pub steer_count: usize,
}

/// Response returned when `stop` signals cooperative cancellation.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct StopAccepted {
    pub run_id: String,
    pub cancelling: bool,
}

/// Summary of a completed, cancelled, or failed run returned by `tail`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailEntry {
    pub run_id: String,
    pub question: String,
    pub answer: String,
    pub status: RunStatus,
    pub steers: Vec<String>,
    pub finished_at_ms: i64,
}

/// Result of [`DispatchCoordinator::tail`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TailResult {
    pub entries: Vec<TailEntry>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_assistant: Option<String>,
}

/// Channel allowing an active run to observe supplemental `steer` instructions injected mid-flight.
#[derive(Debug, Clone, Default)]
pub struct SteerChannel {
    instructions: Arc<Mutex<Vec<String>>>,
    notify: Arc<Notify>,
}

impl SteerChannel {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Appends a supplemental instruction and wakes any awaiting reader.
    pub fn push(&self, instruction: String) -> usize {
        let len = {
            let mut guard = self.instructions.lock().expect("steer lock poisoned");
            guard.push(instruction);
            guard.len()
        };
        self.notify.notify_waiters();
        len
    }

    /// Returns a snapshot of all supplemental instructions injected so far.
    #[must_use]
    pub fn snapshot(&self) -> Vec<String> {
        self.instructions
            .lock()
            .expect("steer lock poisoned")
            .clone()
    }

    /// Waits until at least one new steer instruction arrives.
    pub async fn notified(&self) {
        self.notify.notified().await;
    }
}

/// Context passed into [`DispatchExecutor::execute`] for each run.
#[derive(Clone)]
pub struct DispatchRunContext {
    pub run_id: String,
    pub question: String,
    pub history: Vec<LlmMessage>,
    pub cancellation: CancellationHandle,
    pub steer: SteerChannel,
    pub journal: Arc<DispatchJournal>,
}

/// Outcome returned by [`DispatchExecutor::execute`].
#[derive(Debug, Clone)]
pub struct DispatchRunOutcome {
    pub answer: String,
    pub status: RunStatus,
}

/// Async, mockable task execution backend for [`DispatchCoordinator`].
#[async_trait]
pub trait DispatchExecutor: Send + Sync {
    async fn execute(&self, ctx: DispatchRunContext) -> Result<DispatchRunOutcome>;
}

/// Production [`DispatchExecutor`] backed by [`mosu_agent::AgentEngine`].
pub struct AgentEngineExecutor {
    engine: Arc<AgentEngine>,
}

impl AgentEngineExecutor {
    #[must_use]
    pub fn new(engine: Arc<AgentEngine>) -> Self {
        Self { engine }
    }
}

#[async_trait]
impl DispatchExecutor for AgentEngineExecutor {
    async fn execute(&self, ctx: DispatchRunContext) -> Result<DispatchRunOutcome> {
        let mut rx = self.engine.subscribe_events();
        let journal = Arc::clone(&ctx.journal);
        let dispatch_run_id = ctx.run_id.clone();

        let forward_task = tokio::spawn(async move {
            loop {
                match rx.recv().await {
                    Ok(ev) => forward_agent_event(&journal, &dispatch_run_id, ev),
                    Err(tokio::sync::broadcast::error::RecvError::Lagged(_)) => continue,
                    Err(tokio::sync::broadcast::error::RecvError::Closed) => break,
                }
            }
        });

        let opts = AskOptions {
            history: ctx.history,
            cancellation: Some(ctx.cancellation),
            source: "dispatch".to_string(),
            ..AskOptions::default()
        };

        let result = self.engine.ask(&ctx.question, opts).await;
        forward_task.abort();

        let record = result?;
        Ok(DispatchRunOutcome {
            answer: record.answer,
            status: record.status,
        })
    }
}

fn forward_agent_event(journal: &DispatchJournal, run_id: &str, event: AgentEvent) {
    match event {
        AgentEvent::StepStarted {
            step_index, model, ..
        } => {
            journal.append(
                DispatchEventKind::Status,
                run_id,
                format!("step {step_index} using {model}"),
                Some(json!({ "step_index": step_index, "model": model })),
            );
        }
        AgentEvent::ToolExecuted {
            tool, ok, summary, ..
        } => {
            journal.append(
                DispatchEventKind::ToolFinished,
                run_id,
                format!("{tool}: {summary}"),
                Some(json!({ "tool": tool, "ok": ok })),
            );
        }
        AgentEvent::AuditCompleted {
            ok_to_proceed,
            unverified_numbers,
            relayed_numbers,
            ..
        } => {
            journal.append(
                DispatchEventKind::Status,
                run_id,
                format!(
                    "audit ok={ok_to_proceed} unverified={unverified_numbers} relayed={relayed_numbers}"
                ),
                None,
            );
        }
        AgentEvent::RunStarted { .. }
        | AgentEvent::RunCompleted { .. }
        | AgentEvent::RunCancelled { .. }
        | AgentEvent::RunFailed { .. }
        | AgentEvent::BranchSpawned { .. }
        | AgentEvent::BranchUpdated { .. }
        | AgentEvent::BranchDelivered { .. }
        | AgentEvent::TextDelta { .. }
        | AgentEvent::ContextCompacted { .. }
        | AgentEvent::ReasoningDelta { .. } => {}
    }
}

struct ActiveRun {
    run_id: String,
    cancellation: CancellationHandle,
    steer: SteerChannel,
}

struct QueuedTask {
    run_id: String,
    question: String,
    history: Vec<LlmMessage>,
}

struct CoordinatorInner {
    active: Option<ActiveRun>,
    queue: VecDeque<QueuedTask>,
    tail: VecDeque<TailEntry>,
    completed: HashMap<String, TailEntry>,
}

struct CoordinatorShared {
    inner: Mutex<CoordinatorInner>,
    executor: Arc<dyn DispatchExecutor>,
    journal: Arc<DispatchJournal>,
    completion_notify: Notify,
}

/// Dispatch state machine (`Idle` / `Running`) coordinating `send`, `queue`, `steer`, `stop`,
/// `tail`, and `subscribe(since)`.
#[derive(Clone)]
pub struct DispatchCoordinator {
    shared: Arc<CoordinatorShared>,
}

impl DispatchCoordinator {
    /// Creates a coordinator backed by a custom [`DispatchExecutor`].
    #[must_use]
    pub fn new(executor: Arc<dyn DispatchExecutor>, journal: Arc<DispatchJournal>) -> Self {
        Self {
            shared: Arc::new(CoordinatorShared {
                inner: Mutex::new(CoordinatorInner {
                    active: None,
                    queue: VecDeque::new(),
                    tail: VecDeque::new(),
                    completed: HashMap::new(),
                }),
                executor,
                journal,
                completion_notify: Notify::new(),
            }),
        }
    }

    /// Creates a coordinator wired directly to a [`mosu_agent::AgentEngine`].
    #[must_use]
    pub fn from_agent_engine(engine: Arc<AgentEngine>, journal: Arc<DispatchJournal>) -> Self {
        Self::new(Arc::new(AgentEngineExecutor::new(engine)), journal)
    }

    /// Returns a reference to the underlying [`DispatchJournal`].
    #[must_use]
    pub fn journal(&self) -> &Arc<DispatchJournal> {
        &self.shared.journal
    }

    /// Returns the current [`CoordinatorStatus`].
    #[must_use]
    pub fn status(&self) -> CoordinatorStatus {
        let guard = self.shared.inner.lock().expect("coordinator lock poisoned");
        let state = match &guard.active {
            Some(active) => CoordinatorState::Running {
                run_id: active.run_id.clone(),
            },
            None => CoordinatorState::Idle,
        };
        CoordinatorStatus {
            state,
            queue_len: guard.queue.len(),
            last_seq: self.shared.journal.last_seq(),
            completed_runs: guard.completed.len(),
        }
    }

    /// Starts a new run immediately; explicitly rejects with `BUSY` if another run is active.
    pub fn send(
        &self,
        question: impl Into<String>,
    ) -> std::result::Result<DispatchAccepted, DispatchError> {
        self.send_with_history(question, Vec::new())
    }

    /// Starts a new run with optional conversation history; rejects with `BUSY` when running.
    pub fn send_with_history(
        &self,
        question: impl Into<String>,
        history: Vec<LlmMessage>,
    ) -> std::result::Result<DispatchAccepted, DispatchError> {
        let question = question.into().trim().to_string();
        if question.is_empty() {
            return Err(DispatchError::invalid_request("question 不能为空"));
        }

        let mut guard = self.shared.inner.lock().expect("coordinator lock poisoned");
        if let Some(active) = &guard.active {
            return Err(DispatchError::busy(format!(
                "当前已有任务 {} 正在运行，请使用 queue 排队或 steer 注入补充指令",
                active.run_id
            )));
        }

        let run_id = next_dispatch_run_id();
        self.start_locked(&mut guard, run_id.clone(), question, history);
        Ok(DispatchAccepted {
            run_id,
            status: "running".to_string(),
            queue_position: None,
        })
    }

    /// Starts immediately if `Idle`, or enqueues FIFO if `Running`.
    pub fn queue(
        &self,
        question: impl Into<String>,
    ) -> std::result::Result<DispatchAccepted, DispatchError> {
        self.queue_with_history(question, Vec::new())
    }

    /// Starts immediately if `Idle`, or enqueues FIFO with optional history if `Running`.
    pub fn queue_with_history(
        &self,
        question: impl Into<String>,
        history: Vec<LlmMessage>,
    ) -> std::result::Result<DispatchAccepted, DispatchError> {
        let question = question.into().trim().to_string();
        if question.is_empty() {
            return Err(DispatchError::invalid_request("question 不能为空"));
        }

        let mut guard = self.shared.inner.lock().expect("coordinator lock poisoned");
        let run_id = next_dispatch_run_id();

        if guard.active.is_none() {
            self.start_locked(&mut guard, run_id.clone(), question, history);
            Ok(DispatchAccepted {
                run_id,
                status: "running".to_string(),
                queue_position: None,
            })
        } else {
            guard.queue.push_back(QueuedTask {
                run_id: run_id.clone(),
                question: question.clone(),
                history,
            });
            let pos = guard.queue.len();
            self.shared.journal.append(
                DispatchEventKind::Status,
                &run_id,
                format!("queued at position {pos}: {question}"),
                Some(json!({ "queue_position": pos })),
            );
            Ok(DispatchAccepted {
                run_id,
                status: "queued".to_string(),
                queue_position: Some(pos),
            })
        }
    }

    /// Injects supplemental guidance into the currently active run.
    pub fn steer(
        &self,
        instruction: impl Into<String>,
    ) -> std::result::Result<SteerAccepted, DispatchError> {
        let instruction = instruction.into().trim().to_string();
        if instruction.is_empty() {
            return Err(DispatchError::invalid_request("instruction 不能为空"));
        }

        let guard = self.shared.inner.lock().expect("coordinator lock poisoned");
        let Some(active) = &guard.active else {
            return Err(DispatchError::not_found("当前没有运行中的任务，无法 steer"));
        };

        let run_id = active.run_id.clone();
        let steer_count = active.steer.push(instruction.clone());
        drop(guard);

        self.shared.journal.append(
            DispatchEventKind::Steer,
            &run_id,
            instruction,
            Some(json!({ "steer_count": steer_count })),
        );

        Ok(SteerAccepted {
            run_id,
            steer_count,
        })
    }

    /// Requests cooperative cancellation of the currently active run.
    pub fn stop(&self) -> std::result::Result<StopAccepted, DispatchError> {
        let guard = self.shared.inner.lock().expect("coordinator lock poisoned");
        let Some(active) = &guard.active else {
            return Err(DispatchError::not_cancellable("当前没有运行中的任务"));
        };

        let run_id = active.run_id.clone();
        active.cancellation.cancel();
        drop(guard);

        self.shared.journal.append(
            DispatchEventKind::Status,
            &run_id,
            "cancellation requested",
            None,
        );

        Ok(StopAccepted {
            run_id,
            cancelling: true,
        })
    }

    /// Returns the most recent `limit` finished run summaries and the latest assistant answer.
    #[must_use]
    pub fn tail(&self, limit: usize) -> TailResult {
        let guard = self.shared.inner.lock().expect("coordinator lock poisoned");
        let take = limit.clamp(1, MAX_TAIL_ENTRIES);
        let len = guard.tail.len();
        let skip = len.saturating_sub(take);
        let entries: Vec<TailEntry> = guard.tail.iter().skip(skip).cloned().collect();
        let last_assistant = entries
            .iter()
            .rev()
            .find(|e| !e.answer.is_empty())
            .map(|e| e.answer.clone());
        TailResult {
            entries,
            last_assistant,
        }
    }

    /// Subscribes to the NDJSON event stream starting after cursor `since`.
    #[must_use]
    pub fn subscribe(&self, since: u64, run_id: Option<String>) -> DispatchSubscription {
        self.shared.journal.subscribe(since, run_id)
    }

    /// Waits up to `timeout` for a specific `run_id` to finish and returns its [`TailEntry`].
    pub async fn wait_for_run(&self, run_id: &str, timeout: Duration) -> Option<TailEntry> {
        let deadline = tokio::time::Instant::now() + timeout;
        loop {
            {
                let guard = self.shared.inner.lock().expect("coordinator lock poisoned");
                if let Some(entry) = guard.completed.get(run_id) {
                    return Some(entry.clone());
                }
            }

            let now = tokio::time::Instant::now();
            if now >= deadline {
                return None;
            }
            let remaining = deadline - now;
            let _ = tokio::time::timeout(remaining, self.shared.completion_notify.notified()).await;
        }
    }

    fn start_locked(
        &self,
        guard: &mut CoordinatorInner,
        run_id: String,
        question: String,
        history: Vec<LlmMessage>,
    ) {
        let cancellation = CancellationHandle::new();
        let steer = SteerChannel::new();

        guard.active = Some(ActiveRun {
            run_id: run_id.clone(),
            cancellation: cancellation.clone(),
            steer: steer.clone(),
        });

        self.shared
            .journal
            .append(DispatchEventKind::RunStarted, &run_id, &question, None);
        self.shared
            .journal
            .append(DispatchEventKind::Status, &run_id, "running", None);

        let coord = self.clone();
        let ctx = DispatchRunContext {
            run_id: run_id.clone(),
            question: question.clone(),
            history,
            cancellation: cancellation.clone(),
            steer: steer.clone(),
            journal: Arc::clone(&self.shared.journal),
        };

        tokio::spawn(async move {
            let outcome = coord.shared.executor.execute(ctx).await;
            let steers = steer.snapshot();
            let was_cancelled = cancellation.is_cancelled();

            let (status, answer) = match outcome {
                Ok(res) => {
                    if was_cancelled || res.status == RunStatus::Cancelled {
                        coord.shared.journal.append(
                            DispatchEventKind::RunCancelled,
                            &run_id,
                            if res.answer.is_empty() {
                                "cancelled".to_string()
                            } else {
                                res.answer.clone()
                            },
                            None,
                        );
                        (RunStatus::Cancelled, res.answer)
                    } else if res.status == RunStatus::Failed {
                        coord.shared.journal.append(
                            DispatchEventKind::RunFailed,
                            &run_id,
                            &res.answer,
                            None,
                        );
                        (RunStatus::Failed, res.answer)
                    } else {
                        coord.shared.journal.append(
                            DispatchEventKind::RunCompleted,
                            &run_id,
                            &res.answer,
                            None,
                        );
                        (RunStatus::Completed, res.answer)
                    }
                }
                Err(err) => {
                    if was_cancelled {
                        coord.shared.journal.append(
                            DispatchEventKind::RunCancelled,
                            &run_id,
                            err.to_string(),
                            None,
                        );
                        (RunStatus::Cancelled, String::new())
                    } else {
                        let msg = err.to_string();
                        coord.shared.journal.append(
                            DispatchEventKind::RunFailed,
                            &run_id,
                            &msg,
                            None,
                        );
                        (RunStatus::Failed, msg)
                    }
                }
            };

            let entry = TailEntry {
                run_id: run_id.clone(),
                question,
                answer,
                status,
                steers,
                finished_at_ms: Utc::now().timestamp_millis(),
            };

            {
                let mut guard = coord
                    .shared
                    .inner
                    .lock()
                    .expect("coordinator lock poisoned");
                guard.active = None;
                guard.tail.push_back(entry.clone());
                while guard.tail.len() > MAX_TAIL_ENTRIES {
                    guard.tail.pop_front();
                }
                guard.completed.insert(run_id, entry);

                // Drain next queued task if present.
                if let Some(next) = guard.queue.pop_front() {
                    coord.start_locked(&mut guard, next.run_id, next.question, next.history);
                }
            }

            coord.shared.completion_notify.notify_waiters();
        });
    }
}

fn next_dispatch_run_id() -> String {
    let seq = DISPATCH_RUN_SEQ.fetch_add(1, Ordering::Relaxed);
    let ts = Utc::now().format("%Y%m%d%H%M%S");
    format!("disp_{ts}_{seq:04}")
}

// ---------------------------------------------------------------------------
// Lightweight 127.0.0.1 HTTP/1.1 Dispatch Server
// ---------------------------------------------------------------------------

/// Handle to a running local `127.0.0.1` HTTP/1.1 dispatch server.
pub struct DispatchServer {
    local_addr: SocketAddr,
    shutdown_tx: watch::Sender<bool>,
    task: tokio::task::JoinHandle<()>,
}

impl DispatchServer {
    /// Binds strictly to `127.0.0.1:<port>` (pass `0` for an ephemeral OS-assigned port)
    /// and starts serving requests in the background.
    pub async fn start(
        port: u16,
        token: impl Into<String>,
        coordinator: DispatchCoordinator,
    ) -> Result<Self> {
        let addr = SocketAddr::from((Ipv4Addr::LOCALHOST, port));
        let listener = TcpListener::bind(addr).await?;
        let local_addr = listener.local_addr()?;

        // Defense in depth: guarantee loopback-only binding.
        if !local_addr.ip().is_loopback() {
            return Err(MosuError::InvalidArgument(format!(
                "refusing to bind non-loopback address {local_addr}"
            )));
        }

        let token = Arc::new(token.into());
        let (shutdown_tx, mut shutdown_rx) = watch::channel(false);

        let task = tokio::spawn(async move {
            loop {
                tokio::select! {
                    changed = shutdown_rx.changed() => {
                        if changed.is_err() || *shutdown_rx.borrow() {
                            break;
                        }
                    }
                    accept = listener.accept() => {
                        match accept {
                            Ok((stream, _peer)) => {
                                let token = Arc::clone(&token);
                                let coord = coordinator.clone();
                                tokio::spawn(async move {
                                    let _ = handle_connection(stream, &token, coord).await;
                                });
                            }
                            Err(_) => break,
                        }
                    }
                }
            }
        });

        Ok(Self {
            local_addr,
            shutdown_tx,
            task,
        })
    }

    /// Returns the bound `127.0.0.1:<port>` socket address.
    #[must_use]
    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    /// Returns the base HTTP URL (`http://127.0.0.1:<port>`).
    #[must_use]
    pub fn base_url(&self) -> String {
        format!("http://{}", self.local_addr)
    }

    /// Gracefully stops accepting new connections and waits for the accept loop to exit.
    pub async fn shutdown(self) {
        let _ = self.shutdown_tx.send(true);
        let _ = self.task.await;
    }
}

struct ParsedHttpRequest {
    method: String,
    path: String,
    query: HashMap<String, String>,
    headers: HashMap<String, String>,
    body: Vec<u8>,
}

async fn handle_connection(
    stream: TcpStream,
    expected_token: &str,
    coordinator: DispatchCoordinator,
) -> std::io::Result<()> {
    let (reader_half, mut writer) = stream.into_split();
    let mut reader = BufReader::new(reader_half);

    let req = match read_http_request(&mut reader).await {
        Ok(Some(req)) => req,
        Ok(None) => return Ok(()),
        Err(err) => {
            let (code, reason) = err.http_status();
            write_json_response(
                &mut writer,
                code,
                reason,
                &json!({ "ok": false, "error": err }),
            )
            .await?;
            return Ok(());
        }
    };

    // `/health` is open for local liveness checks.
    if req.method == "GET" && req.path == "/health" {
        let status = coordinator.status();
        write_json_response(
            &mut writer,
            200,
            "OK",
            &json!({ "ok": true, "status": "ok", "coordinator": status }),
        )
        .await?;
        return Ok(());
    }

    // All `/dispatch/*` endpoints require constant-time Bearer token auth.
    let provided = extract_bearer_token(&req.headers).unwrap_or("");
    if !verify_token_ct(expected_token, provided) {
        let err = DispatchError::unauthorized("invalid or missing bearer token");
        write_json_response(
            &mut writer,
            401,
            "Unauthorized",
            &json!({ "ok": false, "error": err }),
        )
        .await?;
        return Ok(());
    }

    match (req.method.as_str(), req.path.as_str()) {
        ("POST", "/dispatch/send") => {
            let question = match extract_string_field(&req.body, &["question", "message", "text"]) {
                Ok(q) => q,
                Err(err) => {
                    let (code, reason) = err.http_status();
                    write_json_response(
                        &mut writer,
                        code,
                        reason,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await?;
                    return Ok(());
                }
            };
            match coordinator.send(question) {
                Ok(res) => {
                    write_json_response(
                        &mut writer,
                        200,
                        "OK",
                        &json!({ "ok": true, "result": res }),
                    )
                    .await?;
                }
                Err(err) => {
                    let (code, reason) = err.http_status();
                    write_json_response(
                        &mut writer,
                        code,
                        reason,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await?;
                }
            }
        }
        ("POST", "/dispatch/queue") => {
            let question = match extract_string_field(&req.body, &["question", "message", "text"]) {
                Ok(q) => q,
                Err(err) => {
                    let (code, reason) = err.http_status();
                    write_json_response(
                        &mut writer,
                        code,
                        reason,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await?;
                    return Ok(());
                }
            };
            match coordinator.queue(question) {
                Ok(res) => {
                    write_json_response(
                        &mut writer,
                        200,
                        "OK",
                        &json!({ "ok": true, "result": res }),
                    )
                    .await?;
                }
                Err(err) => {
                    let (code, reason) = err.http_status();
                    write_json_response(
                        &mut writer,
                        code,
                        reason,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await?;
                }
            }
        }
        ("POST", "/dispatch/steer") => {
            let instruction =
                match extract_string_field(&req.body, &["instruction", "message", "text"]) {
                    Ok(s) => s,
                    Err(err) => {
                        let (code, reason) = err.http_status();
                        write_json_response(
                            &mut writer,
                            code,
                            reason,
                            &json!({ "ok": false, "error": err }),
                        )
                        .await?;
                        return Ok(());
                    }
                };
            match coordinator.steer(instruction) {
                Ok(res) => {
                    write_json_response(
                        &mut writer,
                        200,
                        "OK",
                        &json!({ "ok": true, "result": res }),
                    )
                    .await?;
                }
                Err(err) => {
                    let (code, reason) = err.http_status();
                    write_json_response(
                        &mut writer,
                        code,
                        reason,
                        &json!({ "ok": false, "error": err }),
                    )
                    .await?;
                }
            }
        }
        ("POST", "/dispatch/stop") => match coordinator.stop() {
            Ok(res) => {
                write_json_response(
                    &mut writer,
                    200,
                    "OK",
                    &json!({ "ok": true, "result": res }),
                )
                .await?;
            }
            Err(err) => {
                let (code, reason) = err.http_status();
                write_json_response(
                    &mut writer,
                    code,
                    reason,
                    &json!({ "ok": false, "error": err }),
                )
                .await?;
            }
        },
        ("GET", "/dispatch/tail") => {
            let limit = req
                .query
                .get("limit")
                .and_then(|v| v.parse::<usize>().ok())
                .unwrap_or(10);
            let tail = coordinator.tail(limit);
            write_json_response(
                &mut writer,
                200,
                "OK",
                &json!({ "ok": true, "result": tail }),
            )
            .await?;
        }
        ("GET", "/dispatch/stream") => {
            let since = match req.query.get("since") {
                Some(raw) => match raw.parse::<u64>() {
                    Ok(v) => v,
                    Err(_) => {
                        let err = DispatchError::invalid_request("since 必须是非负整数");
                        write_json_response(
                            &mut writer,
                            400,
                            "Bad Request",
                            &json!({ "ok": false, "error": err }),
                        )
                        .await?;
                        return Ok(());
                    }
                },
                None => 0,
            };
            let run_id = req.query.get("run_id").cloned().filter(|s| !s.is_empty());
            let follow = req
                .query
                .get("follow")
                .map(|v| v != "0" && !v.eq_ignore_ascii_case("false"))
                .unwrap_or(true);
            let max_events = req
                .query
                .get("max_events")
                .and_then(|v| v.parse::<usize>().ok());

            stream_ndjson(&mut writer, coordinator, since, run_id, follow, max_events).await?;
        }
        _ => {
            let err =
                DispatchError::not_found(format!("unknown route {} {}", req.method, req.path));
            write_json_response(
                &mut writer,
                404,
                "Not Found",
                &json!({ "ok": false, "error": err }),
            )
            .await?;
        }
    }

    Ok(())
}

async fn stream_ndjson(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    coordinator: DispatchCoordinator,
    since: u64,
    run_id: Option<String>,
    follow: bool,
    max_events: Option<usize>,
) -> std::io::Result<()> {
    writer
        .write_all(
            b"HTTP/1.1 200 OK\r\n\
              Content-Type: application/x-ndjson; charset=utf-8\r\n\
              Cache-Control: no-store\r\n\
              Connection: close\r\n\r\n",
        )
        .await?;
    writer.flush().await?;

    let mut sub = coordinator.subscribe(since, run_id);
    let mut emitted = 0usize;

    if !follow {
        for ev in sub.drain_replay() {
            if let Some(limit) = max_events
                && emitted >= limit
            {
                break;
            }
            if write_ndjson_event(writer, &ev).await.is_err() {
                break;
            }
            emitted += 1;
        }
        return Ok(());
    }

    while let Some(ev) = sub.next().await {
        if write_ndjson_event(writer, &ev).await.is_err() {
            break;
        }
        emitted += 1;
        if let Some(limit) = max_events
            && emitted >= limit
        {
            break;
        }
    }

    Ok(())
}

async fn write_ndjson_event(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    event: &crate::journal::DispatchEvent,
) -> std::io::Result<()> {
    let mut line = serde_json::to_string(event).unwrap_or_else(|_| "{}".to_string());
    line.push('\n');
    writer.write_all(line.as_bytes()).await?;
    writer.flush().await
}

async fn read_http_request<R: AsyncBufReadExt + AsyncReadExt + Unpin>(
    reader: &mut R,
) -> std::result::Result<Option<ParsedHttpRequest>, DispatchError> {
    let mut request_line = String::new();
    let n = reader
        .read_line(&mut request_line)
        .await
        .map_err(|e| DispatchError::invalid_request(format!("failed to read request line: {e}")))?;
    if n == 0 {
        return Ok(None);
    }

    let trimmed = request_line.trim_end_matches(['\r', '\n']);
    let mut parts = trimmed.split_whitespace();
    let method = parts
        .next()
        .ok_or_else(|| DispatchError::invalid_request("missing HTTP method"))?
        .to_ascii_uppercase();
    let target = parts
        .next()
        .ok_or_else(|| DispatchError::invalid_request("missing request target"))?;

    let (path, query) = parse_target(target);

    let mut headers = HashMap::new();
    for _ in 0..MAX_HEADER_LINES {
        let mut line = String::new();
        let read = reader
            .read_line(&mut line)
            .await
            .map_err(|e| DispatchError::invalid_request(format!("failed to read header: {e}")))?;
        if read == 0 {
            break;
        }
        let line = line.trim_end_matches(['\r', '\n']);
        if line.is_empty() {
            break;
        }
        if let Some((name, value)) = line.split_once(':') {
            headers.insert(name.trim().to_ascii_lowercase(), value.trim().to_string());
        }
    }

    let content_length = headers
        .get("content-length")
        .and_then(|v| v.parse::<usize>().ok())
        .unwrap_or(0);
    if content_length > MAX_REQUEST_BODY_BYTES {
        return Err(DispatchError::new(
            "TOO_LARGE",
            format!("request body exceeds {MAX_REQUEST_BODY_BYTES} bytes"),
        ));
    }

    let mut body = vec![0u8; content_length];
    if content_length > 0 {
        reader
            .read_exact(&mut body)
            .await
            .map_err(|e| DispatchError::invalid_request(format!("failed to read body: {e}")))?;
    }

    Ok(Some(ParsedHttpRequest {
        method,
        path,
        query,
        headers,
        body,
    }))
}

fn parse_target(target: &str) -> (String, HashMap<String, String>) {
    let mut query = HashMap::new();
    let (path, qs) = match target.split_once('?') {
        Some((p, q)) => (p, Some(q)),
        None => (target, None),
    };
    if let Some(qs) = qs {
        for pair in qs.split('&') {
            if pair.is_empty() {
                continue;
            }
            if let Some((k, v)) = pair.split_once('=') {
                query.insert(k.to_string(), v.to_string());
            } else {
                query.insert(pair.to_string(), String::new());
            }
        }
    }
    (path.to_string(), query)
}

fn extract_bearer_token(headers: &HashMap<String, String>) -> Option<&str> {
    let auth = headers.get("authorization")?;
    let mut parts = auth.splitn(2, char::is_whitespace);
    let scheme = parts.next()?;
    let token = parts.next()?.trim();
    if scheme.eq_ignore_ascii_case("bearer") && !token.is_empty() {
        Some(token)
    } else {
        None
    }
}

fn extract_string_field(body: &[u8], keys: &[&str]) -> std::result::Result<String, DispatchError> {
    if body.is_empty() {
        return Err(DispatchError::invalid_request("request body is empty"));
    }
    let value: Value = serde_json::from_slice(body)
        .map_err(|e| DispatchError::new("INVALID_JSON", format!("invalid JSON body: {e}")))?;
    let Some(obj) = value.as_object() else {
        return Err(DispatchError::invalid_request(
            "JSON body must be an object",
        ));
    };
    for key in keys {
        if let Some(s) = obj.get(*key).and_then(Value::as_str) {
            let trimmed = s.trim();
            if !trimmed.is_empty() {
                return Ok(trimmed.to_string());
            }
        }
    }
    Err(DispatchError::invalid_request(format!(
        "missing required string field (expected one of: {})",
        keys.join(", ")
    )))
}

async fn write_json_response(
    writer: &mut tokio::net::tcp::OwnedWriteHalf,
    status_code: u16,
    reason: &str,
    payload: &Value,
) -> std::io::Result<()> {
    let body = serde_json::to_vec(payload).unwrap_or_else(|_| b"{}".to_vec());
    let header = format!(
        "HTTP/1.1 {status_code} {reason}\r\n\
         Content-Type: application/json; charset=utf-8\r\n\
         Content-Length: {}\r\n\
         Cache-Control: no-store\r\n\
         Connection: close\r\n\r\n",
        body.len()
    );
    writer.write_all(header.as_bytes()).await?;
    writer.write_all(&body).await?;
    writer.flush().await
}
