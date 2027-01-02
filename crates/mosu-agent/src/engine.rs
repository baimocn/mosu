//! Async IM butler agent engine: pluggable [`AgentLlm`] trait, OpenAI-compatible
//! HTTP client, tool-calling ReAct loop, cooperative cancellation, multi-agent
//! branch delegation, pooled number audit, 5-stage contract evaluation, and run persistence.

use std::collections::BTreeSet;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Instant;

use async_trait::async_trait;
use chrono::Utc;
use mosu_ai::Scope;
use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::sync::broadcast;
use tokio::sync::mpsc;

use crate::audit::{ContractEvaluationInput, audit_numbers, evaluate_contract, extract_numbers};
use crate::models::StageModelRouting;
use crate::runs::{AgentEvent, AgentStep, RunRecord, RunStatus, RunStore, make_run_id};
use crate::tools::{AgentToolBox, EvidenceItem, EvidenceSource, ToolDefinition};
use crate::tree::{BranchState, BranchTree};

/// System prompt enforcing anti-hallucination and read-only discipline.
pub const DEFAULT_SYSTEM_PROMPT: &str = "\
你是基于本机跨平台聊天数据库的只读 IM 管家分析助手。\
所有统计数字必须通过只读工具（chat_stats / execute_readonly_sql / user_profile / contact_profile / db_health_check）查出，严禁心算或编造数字；\
引用具体原话前必须先调用 search_messages 读到原文；\
复杂多维问题可调用 delegate_tasks 派发子代理分支并行取证，并在结论中核对分支结果。";

/// Message role in an LLM chat conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum LlmRole {
    System,
    User,
    Assistant,
    Tool,
}

/// Tool invocation requested by an LLM assistant turn.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmToolCall {
    pub id: String,
    pub name: String,
    pub arguments: Value,
}

/// Single chat message passed to or returned from [`AgentLlm`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LlmMessage {
    pub role: LlmRole,
    pub content: String,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub tool_calls: Vec<LlmToolCall>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub tool_call_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub name: Option<String>,
}

impl LlmMessage {
    #[must_use]
    pub fn system(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::System,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    #[must_use]
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: LlmRole::User,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: None,
            name: None,
        }
    }

    #[must_use]
    pub fn assistant(content: impl Into<String>, tool_calls: Vec<LlmToolCall>) -> Self {
        Self {
            role: LlmRole::Assistant,
            content: content.into(),
            tool_calls,
            tool_call_id: None,
            name: None,
        }
    }

    #[must_use]
    pub fn tool_result(
        tool_call_id: impl Into<String>,
        name: impl Into<String>,
        content: impl Into<String>,
    ) -> Self {
        Self {
            role: LlmRole::Tool,
            content: content.into(),
            tool_calls: Vec::new(),
            tool_call_id: Some(tool_call_id.into()),
            name: Some(name.into()),
        }
    }
}

/// Completion request sent to an [`AgentLlm`] implementation.
#[derive(Debug, Clone)]
pub struct LlmCompletionRequest {
    pub model: String,
    pub messages: Vec<LlmMessage>,
    pub tools: Vec<ToolDefinition>,
    pub temperature: Option<f32>,
}

/// Completion response returned by an [`AgentLlm`] implementation.
#[derive(Debug, Clone, Default)]
pub struct LlmCompletionResponse {
    pub content: String,
    pub tool_calls: Vec<LlmToolCall>,
    pub prompt_tokens: u64,
    pub completion_tokens: u64,
}

/// Incremental token delta emitted while streaming an LLM response.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LlmStreamDelta {
    Text(String),
    Reasoning(String),
}

/// Async, mockable LLM backend trait for `mosu-agent`.
#[async_trait]
pub trait AgentLlm: Send + Sync {
    /// Default model identifier served by this backend.
    fn model_name(&self) -> &str;

    /// Executes one chat completion turn (optionally requesting tool calls).
    async fn complete(&self, request: LlmCompletionRequest) -> Result<LlmCompletionResponse>;

    /// Streams text deltas through `delta_tx` while producing the aggregate response.
    async fn complete_stream(
        &self,
        request: LlmCompletionRequest,
        _delta_tx: Option<mpsc::UnboundedSender<String>>,
    ) -> Result<LlmCompletionResponse> {
        self.complete(request).await
    }

    /// Streams both text and reasoning deltas while remaining backward-compatible with
    /// implementations that only override [`Self::complete`] or [`Self::complete_stream`].
    async fn complete_stream_events(
        &self,
        request: LlmCompletionRequest,
        event_tx: Option<mpsc::UnboundedSender<LlmStreamDelta>>,
    ) -> Result<LlmCompletionResponse> {
        let Some(event_tx) = event_tx else {
            return self.complete_stream(request, None).await;
        };
        let (text_tx, mut text_rx) = mpsc::unbounded_channel();
        let forward = tokio::spawn(async move {
            while let Some(delta) = text_rx.recv().await {
                let _ = event_tx.send(LlmStreamDelta::Text(delta));
            }
        });
        let result = self.complete_stream(request, Some(text_tx)).await;
        let _ = forward.await;
        result
    }
}

/// Provider-neutral HTTP client implementing [`AgentLlm`] through `mosu-ai`.
#[derive(Debug, Clone)]
pub struct OpenAiAgentLlm {
    base_url: String,
    api_key: String,
    model: String,
    protocol: mosu_ai::Protocol,
    max_tokens: Option<u32>,
    reasoning_effort: Option<String>,
}

impl OpenAiAgentLlm {
    /// Creates a new OpenAI-compatible LLM client.
    #[must_use]
    pub fn new(
        base_url: impl Into<String>,
        api_key: impl Into<String>,
        model: impl Into<String>,
    ) -> Self {
        Self {
            base_url: base_url.into().trim_end_matches('/').to_string(),
            api_key: api_key.into(),
            model: model.into(),
            protocol: mosu_ai::Protocol::OpenAiChat,
            max_tokens: None,
            reasoning_effort: None,
        }
    }

    /// Selects one of the unified OpenAI/Anthropic/Gemini protocols.
    #[must_use]
    pub fn with_protocol(mut self, protocol: mosu_ai::Protocol) -> Self {
        self.protocol = protocol;
        self
    }

    /// Overrides the max output token ceiling sent per completion request.
    #[must_use]
    pub fn with_max_tokens(mut self, max_tokens: Option<u32>) -> Self {
        self.max_tokens = max_tokens;
        self
    }

    /// Sets an optional reasoning depth (`low`, `medium`, `high`, `max`, `xhigh`).
    #[must_use]
    pub fn with_reasoning_effort(mut self, effort: Option<String>) -> Self {
        self.reasoning_effort = effort.filter(|s| !s.trim().is_empty());
        self
    }
}

#[async_trait]
impl AgentLlm for OpenAiAgentLlm {
    fn model_name(&self) -> &str {
        &self.model
    }

    async fn complete(&self, request: LlmCompletionRequest) -> Result<LlmCompletionResponse> {
        self.complete_stream(request, None).await
    }

    async fn complete_stream(
        &self,
        request: LlmCompletionRequest,
        delta_tx: Option<mpsc::UnboundedSender<String>>,
    ) -> Result<LlmCompletionResponse> {
        let Some(delta_tx) = delta_tx else {
            return self.complete_stream_events(request, None).await;
        };
        let (ev_tx, mut ev_rx) = mpsc::unbounded_channel();
        let forward = tokio::spawn(async move {
            while let Some(delta) = ev_rx.recv().await {
                if let LlmStreamDelta::Text(text) = delta {
                    let _ = delta_tx.send(text);
                }
            }
        });
        let result = self.complete_stream_events(request, Some(ev_tx)).await;
        let _ = forward.await;
        result
    }

    async fn complete_stream_events(
        &self,
        request: LlmCompletionRequest,
        event_tx: Option<mpsc::UnboundedSender<LlmStreamDelta>>,
    ) -> Result<LlmCompletionResponse> {
        let model = if request.model.trim().is_empty() {
            self.model.clone()
        } else {
            request.model
        };

        let messages = request
            .messages
            .iter()
            .map(|message| mosu_ai::Message {
                role: match message.role {
                    LlmRole::System => mosu_ai::Role::System,
                    LlmRole::User => mosu_ai::Role::User,
                    LlmRole::Assistant => mosu_ai::Role::Assistant,
                    LlmRole::Tool => mosu_ai::Role::Tool,
                },
                content: message.content.clone(),
                tool_calls: message
                    .tool_calls
                    .iter()
                    .map(|call| mosu_ai::ToolCall {
                        id: call.id.clone(),
                        name: call.name.clone(),
                        arguments: call.arguments.clone(),
                    })
                    .collect(),
                tool_call_id: message.tool_call_id.clone(),
                name: message.name.clone(),
            })
            .collect::<Vec<_>>();
        let tools = request
            .tools
            .iter()
            .map(|tool| mosu_ai::ToolDefinition {
                name: tool.name.clone(),
                description: tool.description.clone(),
                parameters: tool.parameters.clone(),
            })
            .collect::<Vec<_>>();
        let client = mosu_ai::AiClient::new(&self.base_url, &self.api_key, self.protocol)
            .map_err(|error| MosuError::Other(format!("初始化 LLM 客户端失败: {error}")))?;
        let request = mosu_ai::CompletionRequest {
            model,
            messages,
            tools,
            temperature: request.temperature,
            max_tokens: Some(self.max_tokens.unwrap_or(16_384)),
            reasoning_effort: self.reasoning_effort.clone(),
        };
        let response = if let Some(event_tx) = event_tx {
            client
                .stream(request, move |event| match event {
                    mosu_ai::StreamEvent::TextDelta(delta) => {
                        let _ = event_tx.send(LlmStreamDelta::Text(delta));
                    }
                    mosu_ai::StreamEvent::ReasoningDelta(delta) => {
                        let _ = event_tx.send(LlmStreamDelta::Reasoning(delta));
                    }
                    _ => {}
                })
                .await
        } else {
            client.complete(request).await
        }
        .map_err(|error| MosuError::Other(format!("LLM 调用失败: {error}")))?;

        Ok(LlmCompletionResponse {
            content: response.content,
            tool_calls: response
                .tool_calls
                .into_iter()
                .map(|call| LlmToolCall {
                    id: call.id,
                    name: call.name,
                    arguments: call.arguments,
                })
                .collect(),
            prompt_tokens: response.usage.prompt_tokens,
            completion_tokens: response.usage.completion_tokens,
        })
    }
}

/// Cooperative cancellation token backed by an `Arc<AtomicBool>`.
#[derive(Debug, Clone, Default)]
pub struct CancellationHandle {
    cancelled: Arc<AtomicBool>,
}

impl CancellationHandle {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    /// Signals cancellation to any running agent loop holding a clone of this handle.
    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::SeqCst);
    }

    /// Returns `true` if cancellation has been requested.
    #[must_use]
    pub fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::SeqCst)
    }
}

/// Per-query execution options for [`AgentEngine::ask`].
#[derive(Debug, Clone)]
pub struct AskOptions {
    pub max_steps: usize,
    pub max_branch_steps: usize,
    pub history: Vec<LlmMessage>,
    /// `Some` enables the structured, fixed-scope conversation tool surface.
    pub scope: Option<Scope>,
    pub model_routing: Option<StageModelRouting>,
    pub cancellation: Option<CancellationHandle>,
    pub persist: bool,
    pub source: String,
    pub temperature: Option<f32>,
    /// Model-window budget applied to the in-loop tool transcript and the
    /// composition prompt. Unknown windows fall back to a conservative default.
    pub context_budget: crate::context::ContextBudget,
}

impl Default for AskOptions {
    fn default() -> Self {
        Self {
            max_steps: 10,
            max_branch_steps: 4,
            history: Vec::new(),
            scope: None,
            model_routing: None,
            cancellation: None,
            persist: true,
            source: "agent".to_string(),
            temperature: Some(0.2),
            context_budget: crate::context::ContextBudget::default(),
        }
    }
}

/// Read-only IM butler agent engine orchestrating tools, subagent branches,
/// pooled numeric auditing, 5-stage contract verification, event streaming, and run persistence.
pub struct AgentEngine {
    toolbox: Arc<AgentToolBox>,
    collect_llm: Arc<dyn AgentLlm>,
    host: Option<Arc<dyn crate::pi::HostTools>>,
    write_llm: Option<Arc<dyn AgentLlm>>,
    run_store: Option<RunStore>,
    events_tx: broadcast::Sender<AgentEvent>,
}

impl AgentEngine {
    /// Creates a new [`AgentEngine`] with a read-only tool box and primary collection LLM.
    #[must_use]
    pub fn new(toolbox: Arc<AgentToolBox>, collect_llm: Arc<dyn AgentLlm>) -> Self {
        let (events_tx, _) = broadcast::channel(256);
        Self {
            toolbox,
            collect_llm,
            host: None,
            write_llm: None,
            run_store: None,
            events_tx,
        }
    }

    #[must_use]
    pub fn with_host(mut self, host: Arc<dyn crate::pi::HostTools>) -> Self {
        self.host = Some(host);
        self
    }

    /// Attaches a dedicated composition LLM for `distinct_configured_model` cross-checking.
    #[must_use]
    pub fn with_write_llm(mut self, write_llm: Arc<dyn AgentLlm>) -> Self {
        self.write_llm = Some(write_llm);
        self
    }

    /// Attaches a [`RunStore`] for automatic persistence of every completed/cancelled run.
    #[must_use]
    pub fn with_run_store(mut self, store: RunStore) -> Self {
        self.run_store = Some(store);
        self
    }

    /// Subscribes to live [`AgentEvent`] notifications.
    #[must_use]
    pub fn subscribe_events(&self) -> broadcast::Receiver<AgentEvent> {
        self.events_tx.subscribe()
    }

    async fn complete_with_deltas(
        &self,
        llm: Arc<dyn AgentLlm>,
        request: LlmCompletionRequest,
        run_id: &str,
        stage: &str,
        cancellation: Option<&CancellationHandle>,
    ) -> Result<Option<LlmCompletionResponse>> {
        let (delta_tx, mut delta_rx) = mpsc::unbounded_channel();
        let events_tx = self.events_tx.clone();
        let run_id = run_id.to_string();
        let stage = stage.to_string();
        let forward = tokio::spawn(async move {
            while let Some(delta) = delta_rx.recv().await {
                let event = match delta {
                    LlmStreamDelta::Text(delta) => AgentEvent::TextDelta {
                        run_id: run_id.clone(),
                        stage: stage.clone(),
                        delta,
                    },
                    LlmStreamDelta::Reasoning(delta) => AgentEvent::ReasoningDelta {
                        run_id: run_id.clone(),
                        delta,
                    },
                };
                let _ = events_tx.send(event);
            }
        });
        let result = if let Some(cancellation) = cancellation {
            let wait_for_cancellation = async {
                while !cancellation.is_cancelled() {
                    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
                }
            };
            tokio::select! {
                biased;
                _ = wait_for_cancellation => None,
                result = llm.complete_stream_events(request, Some(delta_tx)) => Some(result?),
            }
        } else {
            Some(llm.complete_stream_events(request, Some(delta_tx)).await?)
        };
        let _ = forward.await;
        Ok(result)
    }

    /// Returns a reference to the underlying read-only [`AgentToolBox`].
    #[must_use]
    pub fn toolbox(&self) -> &Arc<AgentToolBox> {
        &self.toolbox
    }

    fn emit(&self, event: AgentEvent) {
        let _ = self.events_tx.send(event);
    }

    /// Keeps the running ReAct transcript inside the model window. Only the bodies of
    /// oversized tool results are rewritten (as complete, source-preserving evidence
    /// references); the tool message, its `tool_call_id` and `name` stay in place so
    /// the assistant `tool_calls` block is never left orphaned.
    fn enforce_request_budget(
        &self,
        messages: &mut [LlmMessage],
        tools: &[ToolDefinition],
        run_id: &str,
        window: usize,
        output_reserve: usize,
        notices: &mut Vec<String>,
    ) -> Result<()> {
        // `messages` already contains the system prompt, the current question and every
        // accumulated tool result, so it is counted once here together with the tool
        // schemas and the reserved output budget.
        let fit = crate::context::fit_request_budget(messages, tools, window, output_reserve);
        if !fit.compactions.is_empty() {
            let items = fit.compactions.len();
            let note = format!(
                "工具结果较大，已按完整证据单元压缩 {items} 项；来源、摘要与证据编号已保留，完整数据可按证据编号检索后再取证。"
            );
            notices.push(note.clone());
            self.emit(AgentEvent::ContextCompacted {
                run_id: run_id.to_string(),
                stage: "collect".to_string(),
                items,
                note,
            });
        }
        // Re-check the *whole* request after compaction. If it still does not fit we
        // must fail clearly rather than send an over-budget request.
        if !fit.fits {
            let note = format!(
                "本轮请求超出模型上下文窗口（约 {} tokens，上限 {}）：已按完整证据单元压缩工具结果仍无法容纳，请缩小范围、减少证据或缩短问题后重试。",
                fit.total_tokens, fit.window_tokens
            );
            notices.push(note.clone());
            return Err(MosuError::InvalidArgument(note));
        }
        Ok(())
    }

    /// Runs an end-to-end IM butler Q&A turn:
    /// ReAct tool loop -> optional subagent delegation -> optional distinct-model composition ->
    /// pooled number audit -> 5-stage contract verification -> run persistence.
    pub async fn ask(&self, question: &str, opts: AskOptions) -> Result<RunRecord> {
        let run_id = make_run_id();
        let started = Instant::now();
        let created_at_ms = Utc::now().timestamp_millis();
        let cancel = opts.cancellation.clone().unwrap_or_default();

        let mut routing = opts.model_routing.clone().unwrap_or_else(|| {
            if let Some(writer) = &self.write_llm {
                StageModelRouting::dual_stage(
                    crate::models::StageModelSpec::new(self.collect_llm.model_name()),
                    crate::models::StageModelSpec::new(writer.model_name()),
                )
            } else {
                StageModelRouting::single_model(self.collect_llm.model_name())
            }
        });

        self.emit(AgentEvent::RunStarted {
            run_id: run_id.clone(),
            question: question.to_string(),
        });

        let mut messages = Vec::new();
        let mut prompt = DEFAULT_SYSTEM_PROMPT.to_string();
        let mut extra = Vec::new();
        if let Some(host) = &self.host {
            prompt = prompt.replace("只读 IM 管家分析助手", "IM 管家。聊天数据库仅允许只读查询");
            prompt.push_str(&host.instructions());
            extra = host.definitions();
        }
        messages.push(LlmMessage::system(prompt));
        messages.extend(opts.history.iter().cloned());
        messages.push(LlmMessage::user(question));

        let mut tools = opts.scope.as_ref().map_or_else(
            AgentToolBox::tool_definitions,
            AgentToolBox::conversation_tool_definitions,
        );
        if opts.scope.is_some()
            && self.host.is_some()
            && let Some(delegate) = AgentToolBox::tool_definitions()
                .into_iter()
                .find(|t| t.name == "delegate_tasks")
        {
            tools.push(delegate);
        }
        tools.extend(extra.iter().cloned());
        let context_window = opts
            .context_budget
            .model_window_tokens
            .unwrap_or(crate::context::DEFAULT_CONTEXT_WINDOW_TOKENS);
        let mut context_notices: Vec<String> = Vec::new();
        let mut steps: Vec<AgentStep> = Vec::new();
        let mut tools_called: Vec<String> = Vec::new();
        let mut evidence: Vec<EvidenceItem> = Vec::new();
        let mut primary_numbers: BTreeSet<String> = BTreeSet::new();
        let mut branches = BranchTree::new();

        let mut raw_answer = String::new();
        let mut status = RunStatus::Completed;
        let mut error_msg: Option<String> = None;

        let mut pi = crate::pi::start(
            json!({"tools":tools,"model":routing.collect.model,"question":question}),
        );
        let mut pending = std::collections::VecDeque::<LlmToolCall>::new();
        let mut rounds = 0;
        let mut executed = false;
        let mut local_used = false;
        loop {
            let Some((req, reply)) = pi.recv().await else {
                status = RunStatus::Failed;
                error_msg = Some("Pi 内核意外终止".into());
                break;
            };
            if cancel.is_cancelled() {
                status = RunStatus::Cancelled;
                error_msg = Some("任务已由用户取消".to_string());
                self.emit(AgentEvent::RunCancelled {
                    run_id: run_id.clone(),
                    reason: "cancelled before LLM step".to_string(),
                });
                break;
            }

            if req.op == "done" {
                raw_answer = req.args.as_str().unwrap_or_default().to_owned();
                let _ = reply.send("null".into());
                break;
            }
            if req.op == "next" && pending.is_empty() {
                if rounds >= opts.max_steps.max(1) {
                    break;
                }
                let step_idx = rounds;
                rounds += 1;
                self.emit(AgentEvent::StepStarted {
                    run_id: run_id.clone(),
                    step_index: step_idx,
                    model: routing.collect.model.clone(),
                });

                // Enforce the input budget before the call: system prompt, tool schemas,
                // current question and every accumulated tool result all count. Oversized
                // tool results are compacted as complete, source-preserving evidence units.
                // If the request still cannot fit, fail clearly instead of sending it.
                if let Err(err) = self.enforce_request_budget(
                    &mut messages,
                    &tools,
                    &run_id,
                    context_window,
                    opts.context_budget.output_reserve_tokens,
                    &mut context_notices,
                ) {
                    status = RunStatus::Failed;
                    error_msg = Some(err.to_string());
                    self.emit(AgentEvent::RunFailed {
                        run_id: run_id.clone(),
                        error: err.to_string(),
                    });
                    break;
                }

                let resp = match self
                    .complete_with_deltas(
                        self.collect_llm.clone(),
                        LlmCompletionRequest {
                            model: routing.collect.model.clone(),
                            messages: messages.clone(),
                            tools: tools.clone(),
                            temperature: opts.temperature,
                        },
                        &run_id,
                        "collect",
                        Some(&cancel),
                    )
                    .await
                {
                    Ok(Some(r)) => r,
                    Ok(None) => {
                        status = RunStatus::Cancelled;
                        error_msg = Some("任务已由用户取消".to_string());
                        self.emit(AgentEvent::RunCancelled {
                            run_id: run_id.clone(),
                            reason: "cancelled during collection model request".to_string(),
                        });
                        break;
                    }
                    Err(err) => {
                        status = RunStatus::Failed;
                        error_msg = Some(err.to_string());
                        self.emit(AgentEvent::RunFailed {
                            run_id: run_id.clone(),
                            error: err.to_string(),
                        });
                        break;
                    }
                };

                if !resp.tool_calls.is_empty() {
                    messages.push(LlmMessage::assistant(
                        resp.content.clone(),
                        resp.tool_calls.clone(),
                    ));
                }
                let _ =
                    reply.send(json!({"text":resp.content,"calls":resp.tool_calls}).to_string());
                pending = resp.tool_calls.into();
                continue;
            }
            let step_idx = rounds.saturating_sub(1);
            let Some(mut tc) = pending.front().filter(|tc| tc.id == req.id).cloned() else {
                status = RunStatus::Failed;
                error_msg = Some(format!("Pi 内核执行失败 ({})", req.op));
                break;
            };
            if req.op == "result" {
                let content = req.args["content"][0]["text"]
                    .as_str()
                    .unwrap_or("工具未返回结果");
                if !executed {
                    steps.push(AgentStep {
                        index: steps.len(),
                        tool: tc.name.clone(),
                        arguments: Value::Null,
                        ok: false,
                        summary: "Pi 拒绝了未注册工具或无效参数".into(),
                        evidence_id: None,
                        elapsed_ms: 0,
                    });
                    self.emit(AgentEvent::ToolExecuted {
                        run_id: run_id.clone(),
                        step_index: step_idx,
                        tool: tc.name.clone(),
                        ok: false,
                        summary: "工具参数未通过 Pi 校验".into(),
                    });
                }
                messages.push(LlmMessage::tool_result(tc.id, tc.name, content.to_owned()));
                pending.pop_front();
                executed = false;
                let _ = reply.send("null".into());
                continue;
            }
            if req.op != "tool" || executed {
                status = RunStatus::Failed;
                error_msg = Some("Pi 工具调用顺序异常".into());
                break;
            }
            executed = true;
            tc.arguments = req.args;
            let t0 = Instant::now();
            if let Some(host) = self
                .host
                .as_ref()
                .filter(|_| extra.iter().any(|d| d.name == tc.name))
            {
                local_used = true;
                let result = host.execute(&tc, &cancel, opts.scope.as_ref()).await;
                let ok = result.is_ok();
                let summary = if ok {
                    "本机操作完成"
                } else {
                    "本机操作取消或失败"
                }
                .to_string();
                steps.push(AgentStep {
                    index: steps.len(),
                    tool: tc.name.clone(),
                    arguments: tc
                        .arguments
                        .get("path")
                        .and_then(Value::as_str)
                        .filter(|_| {
                            matches!(tc.name.as_str(), "read" | "grep" | "ls" | "write" | "edit")
                        })
                        .map(|path| json!({"path":path.chars().take(500).collect::<String>()}))
                        .unwrap_or(Value::Null),
                    ok,
                    summary: summary.clone(),
                    evidence_id: None,
                    elapsed_ms: u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX),
                });
                self.emit(AgentEvent::ToolExecuted {
                    run_id: run_id.clone(),
                    step_index: step_idx,
                    tool: tc.name,
                    ok,
                    summary,
                });
                let data = result.unwrap_or_else(|e| json!({"error":e}));
                let _ = reply.send(json!({"data":data,"failed":!ok}).to_string());
                continue;
            }
            if tc.name == "delegate_tasks" && (opts.scope.is_none() || self.host.is_some()) {
                let goals: Vec<String> = tc
                    .arguments
                    .get("goals")
                    .and_then(Value::as_array)
                    .map(|arr| {
                        arr.iter()
                            .filter_map(Value::as_str)
                            .map(str::trim)
                            .filter(|s| !s.is_empty())
                            .take(4)
                            .map(ToOwned::to_owned)
                            .collect()
                    })
                    .unwrap_or_default();

                let payload = self
                    .run_delegated_branches(
                        &run_id,
                        &goals,
                        &routing.collect.model,
                        opts.max_branch_steps,
                        opts.temperature,
                        &cancel,
                        &mut branches,
                        opts.scope.as_ref(),
                    )
                    .await;
                let summary = format!("派发并回收 {} 个子代理分支", goals.len());
                let elapsed_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                steps.push(AgentStep {
                    index: steps.len(),
                    tool: tc.name.clone(),
                    arguments: tc.arguments.clone(),
                    ok: true,
                    summary: summary.clone(),
                    evidence_id: None,
                    elapsed_ms,
                });
                self.emit(AgentEvent::ToolExecuted {
                    run_id: run_id.clone(),
                    step_index: step_idx,
                    tool: tc.name.clone(),
                    ok: true,
                    summary,
                });
                let _ = reply.send(json!({"data":payload,"failed":false}).to_string());
                continue;
            }

            tools_called.push(tc.name.clone());
            match opts.scope.as_ref().map_or_else(
                || self.toolbox.execute_tool(&tc.name, &tc.arguments),
                |scope| {
                    self.toolbox
                        .execute_conversation_tool(&tc.name, &tc.arguments, scope)
                },
            ) {
                Ok(ev) => {
                    primary_numbers.extend(ev.numbers.iter().cloned());
                    let summary = ev.summary.clone();
                    let ev_id = ev.id.clone();
                    let tool_payload = json!({
                        "evidence_id": ev.id,
                        "source": ev.source,
                        "scope": ev.scope,
                        "summary": ev.summary,
                        "data": ev.data,
                    });
                    evidence.push(ev);

                    let elapsed_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                    steps.push(AgentStep {
                        index: steps.len(),
                        tool: tc.name.clone(),
                        arguments: tc.arguments.clone(),
                        ok: true,
                        summary: summary.clone(),
                        evidence_id: Some(ev_id),
                        elapsed_ms,
                    });
                    self.emit(AgentEvent::ToolExecuted {
                        run_id: run_id.clone(),
                        step_index: step_idx,
                        tool: tc.name.clone(),
                        ok: true,
                        summary,
                    });
                    let _ = reply.send(json!({"data":tool_payload,"failed":false}).to_string());
                }
                Err(err) => {
                    let summary = format!("工具执行被拒绝或失败：{err}");
                    let elapsed_ms = u64::try_from(t0.elapsed().as_millis()).unwrap_or(u64::MAX);
                    steps.push(AgentStep {
                        index: steps.len(),
                        tool: tc.name.clone(),
                        arguments: tc.arguments.clone(),
                        ok: false,
                        summary: summary.clone(),
                        evidence_id: None,
                        elapsed_ms,
                    });
                    self.emit(AgentEvent::ToolExecuted {
                        run_id: run_id.clone(),
                        step_index: step_idx,
                        tool: tc.name.clone(),
                        ok: false,
                        summary: summary.clone(),
                    });
                    let _ = reply
                        .send(json!({"data":{"error":err.to_string()},"failed":true}).to_string());
                }
            }
        }
        drop(pi);
        // If the collector exhausted `max_steps` while still issuing tool calls and
        // never produced a final text answer, request one final tool-free synthesis
        // turn from the already-gathered evidence rather than returning a blank answer.
        if status == RunStatus::Completed
            && raw_answer.trim().is_empty()
            && (local_used || !evidence.is_empty())
        {
            messages.push(LlmMessage::user(
                "已达到本轮最大工具调用步数。请停止继续调用工具，直接基于上方已经获取的证据给出简洁、准确的最终回答，并标注无法核实的部分。",
            ));
            if self
                .enforce_request_budget(
                    &mut messages,
                    &[],
                    &run_id,
                    context_window,
                    opts.context_budget.output_reserve_tokens,
                    &mut context_notices,
                )
                .is_ok()
            {
                match self
                    .complete_with_deltas(
                        self.collect_llm.clone(),
                        LlmCompletionRequest {
                            model: routing.collect.model.clone(),
                            messages: messages.clone(),
                            tools: Vec::new(),
                            temperature: opts.temperature,
                        },
                        &run_id,
                        "collect",
                        Some(&cancel),
                    )
                    .await
                {
                    Ok(Some(final_resp)) => raw_answer = final_resp.content,
                    Ok(None) => {
                        status = RunStatus::Cancelled;
                        error_msg = Some("任务已由用户取消".to_string());
                        self.emit(AgentEvent::RunCancelled {
                            run_id: run_id.clone(),
                            reason: "cancelled during final synthesis step".to_string(),
                        });
                    }
                    Err(err) => {
                        status = RunStatus::Failed;
                        error_msg = Some(err.to_string());
                        self.emit(AgentEvent::RunFailed {
                            run_id: run_id.clone(),
                            error: err.to_string(),
                        });
                    }
                }
            }
        }

        // Optional independent composition stage when distinct_configured_model() holds.
        if status == RunStatus::Completed
            // An evidence-only writer cannot see private, transient host results.
            && !local_used
            && routing.distinct_configured_model()
            && let Some(writer) = &self.write_llm
            && let Some(write_spec) = &routing.write
            && !evidence.is_empty()
        {
            let write_system = "你是独立成文审校模型，仅根据下方工具证据写最终结论，严禁编造证据之外的数字或原话。";
            let write_fixed = crate::context::estimate_text_tokens(write_system)
                .saturating_add(opts.context_budget.output_reserve_tokens)
                .saturating_add(256);
            // Start from the assembled history and shrink it if needed so the write
            // stage also respects the input budget. Oldest non-system messages are
            // dropped first, keeping the authoritative Scope system message.
            let mut write_history: Vec<LlmMessage> = opts.history.clone();
            let mut dropped_history = false;
            let mut compose_available = 0usize;
            loop {
                let history_tokens = crate::context::estimate_messages_tokens(&write_history);
                let remaining = context_window
                    .saturating_sub(write_fixed)
                    .saturating_sub(history_tokens);
                if remaining >= 256 {
                    compose_available = remaining.saturating_sub(64);
                    break;
                }
                if let Some(pos) = (0..write_history.len())
                    .find(|index| write_history[*index].role != LlmRole::System)
                {
                    write_history.remove(pos);
                    dropped_history = true;
                } else if write_history.len() > 1 {
                    write_history.remove(0);
                    dropped_history = true;
                } else {
                    break;
                }
            }
            if dropped_history {
                let note =
                    "成文阶段为控制输入预算，未纳入部分较早对话；如结论需要前文，请缩小范围后重试。"
                        .to_string();
                context_notices.push(note);
            }
            let (write_prompt, compose_omitted) =
                build_compose_prompt(question, &evidence, &branches, compose_available);
            if compose_omitted > 0 {
                let note = format!(
                    "成文阶段的证据较多，已按完整证据单元压缩 {compose_omitted} 项；来源与证据编号已保留，完整数据可按证据编号检索。"
                );
                context_notices.push(note.clone());
                self.emit(AgentEvent::ContextCompacted {
                    run_id: run_id.clone(),
                    stage: "write".to_string(),
                    items: compose_omitted,
                    note,
                });
            }
            let mut write_messages = vec![LlmMessage::system(write_system)];
            // Preserve the authoritative Scope's system role instead of flattening
            // trusted instructions and untrusted history into one user message.
            write_messages.extend(write_history);
            write_messages.push(LlmMessage::user(write_prompt));
            let write_total = write_fixed
                .saturating_add(crate::context::estimate_messages_tokens(&write_messages));
            if write_total > context_window {
                // Controlled degradation: keep the collect-stage draft instead of
                // sending an over-budget composition request.
                let note = format!(
                    "成文阶段的上下文仍超出模型窗口（约 {write_total} tokens，上限 {context_window}），已回退取证模型草稿；请缩小范围或减少证据后重试。"
                );
                context_notices.push(note);
                routing.compose_error = Some("成文阶段超预算，已回退取证草稿".into());
            } else {
                match self
                    .complete_with_deltas(
                        writer.clone(),
                        LlmCompletionRequest {
                            model: write_spec.model.clone(),
                            messages: write_messages,
                            tools: Vec::new(),
                            temperature: opts.temperature,
                        },
                        &run_id,
                        "write",
                        Some(&cancel),
                    )
                    .await
                {
                    Ok(Some(composed)) if !composed.content.trim().is_empty() => {
                        raw_answer = composed.content;
                        routing.applied = true;
                    }
                    Ok(Some(_)) => {
                        routing.compose_error =
                            Some("成文模型返回空内容，已回退取证模型草稿".into());
                    }
                    Ok(None) => {
                        status = RunStatus::Cancelled;
                        error_msg = Some("任务已由用户取消".to_string());
                        self.emit(AgentEvent::RunCancelled {
                            run_id: run_id.clone(),
                            reason: "cancelled during composition model request".to_string(),
                        });
                    }
                    Err(err) => {
                        routing.compose_error = Some(err.to_string());
                    }
                }
            }
        }

        // Apply explicit parent adoption marks (`mosu-accepted: <branch_id>`) from the answer.
        branches.apply_adopt_marks(&raw_answer, "main");
        let settlement = branches.settlement_report();
        let relay_numbers = branches.all_branch_numbers();

        // Pooled number audit (must evaluate `raw_answer` before attaching footnotes!).
        let number_audit = audit_numbers(&raw_answer, &primary_numbers, &relay_numbers);
        let contract = evaluate_contract(&ContractEvaluationInput {
            answer: &raw_answer,
            tools_called: &tools_called,
            evidence: &evidence,
            number_audit: &number_audit,
            model_routing: &routing,
            branches: &branches,
        });

        let final_answer = match number_audit.markdown_footnote() {
            Some(note) if !raw_answer.trim().is_empty() => format!("{raw_answer}\n\n---\n\n{note}"),
            _ => raw_answer.clone(),
        };

        self.emit(AgentEvent::AuditCompleted {
            run_id: run_id.clone(),
            ok_to_proceed: contract.ok_to_proceed,
            unverified_numbers: number_audit.unverified.len(),
            relayed_numbers: number_audit.relayed.len(),
        });

        let elapsed_ms = u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX);
        let mut record = RunRecord {
            id: run_id.clone(),
            question: question.to_string(),
            raw_answer,
            answer: final_answer,
            status,
            source: opts.source,
            created_at_ms,
            saved_at_ms: Utc::now().timestamp_millis(),
            elapsed_ms,
            model_routing: routing,
            steps,
            evidence,
            primary_numbers,
            relay_numbers,
            branches,
            settlement,
            number_audit,
            contract,
            context_notices: context_notices.clone(),
            error: error_msg,
        };

        if opts.persist
            && let Some(store) = &self.run_store
        {
            let _ = store.save(&mut record)?;
        }

        if record.status == RunStatus::Completed {
            self.emit(AgentEvent::RunCompleted {
                run_id: record.id.clone(),
                elapsed_ms,
            });
        }

        Ok(record)
    }

    #[allow(clippy::too_many_arguments)]
    async fn run_delegated_branches(
        &self,
        run_id: &str,
        goals: &[String],
        model: &str,
        max_branch_steps: usize,
        temperature: Option<f32>,
        cancel: &CancellationHandle,
        tree: &mut BranchTree,
        scope: Option<&Scope>,
    ) -> Value {
        let sub_tools: Vec<ToolDefinition> = scope
            .map_or_else(
                AgentToolBox::tool_definitions,
                AgentToolBox::conversation_tool_definitions,
            )
            .into_iter()
            .filter(|t| t.name != "delegate_tasks")
            .collect();

        let mut jobs = Vec::new();
        for goal in goals {
            let branch_id = tree.spawn_root(goal.clone());
            let (lane, color) = tree
                .find(&branch_id)
                .map(|b| (b.lane, b.lane_color.clone()))
                .unwrap_or((0, "#3b82f6".to_string()));
            self.emit(AgentEvent::BranchSpawned {
                run_id: run_id.to_string(),
                branch_id: branch_id.clone(),
                parent_id: None,
                lane,
                lane_color: color,
                goal: goal.clone(),
            });

            if let Some(node) = tree.find_mut(&branch_id) {
                node.state = BranchState::Running;
            }
            self.emit(AgentEvent::BranchUpdated {
                run_id: run_id.to_string(),
                branch_id: branch_id.clone(),
                state: BranchState::Running,
            });

            jobs.push((goal.clone(), branch_id));
        }
        let results = futures_util::future::join_all(jobs.into_iter().map(|(goal, branch_id)| {
            let sub_tools = &sub_tools;
            async move {
                let mut sub_msgs = vec![
                    LlmMessage::system(
                        "你是只读子代理分支，仅负责围绕给定子目标调用只读工具取证并给出简明结论。",
                    ),
                    LlmMessage::user(goal.clone()),
                ];
                let mut branch_report = String::new();
                let mut branch_evidence = Vec::new();
                let mut branch_numbers = BTreeSet::new();
                let mut branch_state = BranchState::Complete;
                let mut branch_error = None;

                for _ in 0..max_branch_steps.max(1) {
                    if cancel.is_cancelled() {
                        branch_state = BranchState::Cancelled;
                        branch_error = Some("cancelled".to_string());
                        break;
                    }
                    match self
                        .complete_with_deltas(
                            self.collect_llm.clone(),
                            LlmCompletionRequest {
                                model: model.to_string(),
                                messages: sub_msgs.clone(),
                                tools: sub_tools.clone(),
                                temperature,
                            },
                            run_id,
                            "branch",
                            Some(cancel),
                        )
                        .await
                    {
                        Ok(Some(resp)) => {
                            if resp.tool_calls.is_empty() {
                                branch_report = resp.content;
                                break;
                            }
                            sub_msgs.push(LlmMessage::assistant(
                                resp.content.clone(),
                                resp.tool_calls.clone(),
                            ));
                            for tc in resp.tool_calls {
                                match scope.map_or_else(
                                    || self.toolbox.execute_tool(&tc.name, &tc.arguments),
                                    |scope| {
                                        self.toolbox.execute_conversation_tool(
                                            &tc.name,
                                            &tc.arguments,
                                            scope,
                                        )
                                    },
                                ) {
                                    Ok(mut ev) => {
                                        branch_numbers.extend(ev.numbers.iter().cloned());
                                        let payload =
                                            serde_json::to_string(&ev.data).unwrap_or_default();
                                        ev.source = EvidenceSource::SubagentRelay;
                                        branch_evidence.push(ev);
                                        sub_msgs
                                            .push(LlmMessage::tool_result(tc.id, tc.name, payload));
                                    }
                                    Err(err) => {
                                        sub_msgs.push(LlmMessage::tool_result(
                                            tc.id,
                                            tc.name,
                                            json!({ "error": err.to_string() }).to_string(),
                                        ));
                                    }
                                }
                            }
                        }
                        Ok(None) => {
                            branch_state = BranchState::Cancelled;
                            branch_error = Some("cancelled".to_string());
                            break;
                        }
                        Err(err) => {
                            branch_state = BranchState::Failed;
                            branch_error = Some(err.to_string());
                            break;
                        }
                    }
                }

                if branch_numbers.is_empty() && !branch_report.is_empty() {
                    branch_numbers.extend(extract_numbers(&branch_report));
                }

                (
                    goal,
                    branch_id,
                    branch_report,
                    branch_evidence,
                    branch_numbers,
                    branch_state,
                    branch_error,
                )
            }
        }))
        .await;
        let mut rows = Vec::new();
        for (
            goal,
            branch_id,
            branch_report,
            branch_evidence,
            branch_numbers,
            branch_state,
            branch_error,
        ) in results
        {
            if let Some(node) = tree.find_mut(&branch_id) {
                node.state = branch_state;
                node.report = branch_report.clone();
                node.evidence = branch_evidence;
                node.numbers = branch_numbers;
                node.error = branch_error.clone();
                // Programmatic delivery receipt upon returning to the main agent.
                node.mark_delivered("main");
            }

            self.emit(AgentEvent::BranchUpdated {
                run_id: run_id.to_string(),
                branch_id: branch_id.clone(),
                state: branch_state,
            });
            self.emit(AgentEvent::BranchDelivered {
                run_id: run_id.to_string(),
                branch_id: branch_id.clone(),
                delivered_to: "main".to_string(),
            });

            rows.push(json!({
                "branch_id": branch_id,
                "goal": goal,
                "state": branch_state,
                "report": branch_report,
                "error": branch_error,
            }));
        }

        json!({
            "branch_count": rows.len(),
            "branches": rows,
            "note": "以上为子代理独立取证结果，如采信请在答案中显式核对并可附 `mosu-accepted: <branch_id>`。"
        })
    }
}

fn build_compose_prompt(
    question: &str,
    evidence: &[EvidenceItem],
    branches: &BranchTree,
    budget_tokens: usize,
) -> (String, usize) {
    let mut lines = Vec::new();
    let mut used = 0_usize;
    let mut omitted = 0_usize;
    let push = |lines: &mut Vec<String>, used: &mut usize, line: String| {
        *used = used.saturating_add(crate::context::estimate_text_tokens(&line));
        lines.push(line);
    };
    push(&mut lines, &mut used, format!("当前用户问题：{question}"));
    push(&mut lines, &mut used, "已采集工具证据：".to_string());
    for ev in evidence {
        let full = format!(
            "- [{} | {:?}] {}: {}",
            ev.tool, ev.source, ev.summary, ev.data
        );
        let compact = format!(
            "- [{} | {:?}] {}（数据较大已按完整证据单元省略，可按证据编号 {} 检索后再取证）",
            ev.tool, ev.source, ev.summary, ev.id
        );
        let full_tokens = crate::context::estimate_text_tokens(&full);
        if used.saturating_add(full_tokens) <= budget_tokens {
            push(&mut lines, &mut used, full);
        } else {
            omitted += 1;
            push(&mut lines, &mut used, compact);
        }
    }
    if !branches.roots.is_empty() {
        push(
            &mut lines,
            &mut used,
            "子代理分支回报（经转述）：".to_string(),
        );
        for b in &branches.roots {
            let full = format!("- [{} | {}] {}", b.id, b.goal, b.report);
            let compact = format!(
                "- [{} | {}] （分支回报较长已省略，可按分支 {} 查看）",
                b.id, b.goal, b.id
            );
            if used.saturating_add(crate::context::estimate_text_tokens(&full)) <= budget_tokens {
                push(&mut lines, &mut used, full);
            } else {
                omitted += 1;
                push(&mut lines, &mut used, compact);
            }
        }
    }
    push(
        &mut lines,
        &mut used,
        "请严格基于上述证据写出简洁、准确的中文回答，不得引入证据之外的统计数字。".to_string(),
    );
    (lines.join("\n"), omitted)
}
