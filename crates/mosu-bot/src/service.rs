//! `BotService`: orchestrates personal corpus RAG, prompt assembly, LLM generation,
//! hard style checking, automatic feedback-driven rewrite retries, and per-`(conv_id, persona_id)`
//! conversation history.

use std::collections::HashMap;
use std::sync::Arc;

use mosu_model::Result;
use serde::{Deserialize, Serialize};
use tokio::sync::Mutex;

use crate::checker::StyleChecker;
use crate::corpus::{CorpusSample, StyleRetriever};
use crate::llm::{ChatMessage, LlmClient};
use crate::persona::Persona;

/// Default maximum rewrite retries after the initial LLM attempt fails style checks.
pub const DEFAULT_MAX_RETRIES: usize = 2;

/// Default number of style reference samples retrieved per turn.
pub const DEFAULT_TOP_K: usize = 5;

/// Default maximum number of conversation turns retained per `(conv_id, persona_id)` bucket.
pub const DEFAULT_HISTORY_TURNS: usize = 20;

/// Result returned by [`BotService::chat`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct BotReply {
    /// Final reply text produced by the bot.
    pub reply: String,
    /// Total number of LLM calls made for this turn (`1..=max_retries + 1`).
    pub tries: usize,
    /// Whether the final reply passed [`StyleChecker`].
    pub passed: bool,
    /// Style violations remaining on the final reply (empty when `passed` is `true`).
    pub violations: Vec<String>,
    /// Number of personal style corpus samples injected into the prompt.
    pub retrieved_count: usize,
}

/// Digital twin bot service decoupled from raw chat databases.
pub struct BotService {
    retriever: StyleRetriever,
    persona: Persona,
    checker: StyleChecker,
    llm: Arc<dyn LlmClient>,
    history: Mutex<HashMap<(String, String), Vec<ChatMessage>>>,
    max_retries: usize,
    top_k: usize,
    history_limit: usize,
}

impl BotService {
    /// Create a new [`BotService`] from its core components.
    pub fn new(
        retriever: StyleRetriever,
        persona: Persona,
        checker: StyleChecker,
        llm: Arc<dyn LlmClient>,
    ) -> Self {
        Self {
            retriever,
            persona,
            checker,
            llm,
            history: Mutex::new(HashMap::new()),
            max_retries: DEFAULT_MAX_RETRIES,
            top_k: DEFAULT_TOP_K,
            history_limit: DEFAULT_HISTORY_TURNS,
        }
    }

    /// Set the maximum number of automatic rewrite retries on style violations (default: `2`).
    pub fn with_max_retries(mut self, max_retries: usize) -> Self {
        self.max_retries = max_retries;
        self
    }

    /// Set the number of corpus samples retrieved per turn (default: `5`).
    pub fn with_top_k(mut self, top_k: usize) -> Self {
        self.top_k = top_k;
        self
    }

    /// Set the maximum number of `(user, assistant)` turns kept per bucket (default: `20`).
    pub fn with_history_limit(mut self, history_limit: usize) -> Self {
        self.history_limit = history_limit;
        self
    }

    /// Access the active [`Persona`].
    pub fn persona(&self) -> &Persona {
        &self.persona
    }

    /// Switch the active [`Persona`] and update the [`StyleChecker`] to match its constraints.
    pub fn set_persona(&mut self, persona: Persona) {
        self.checker = StyleChecker::from_persona(&persona);
        self.persona = persona;
    }

    /// Access the underlying [`StyleRetriever`].
    pub fn retriever(&self) -> &StyleRetriever {
        &self.retriever
    }

    /// Access the underlying [`StyleChecker`].
    pub fn checker(&self) -> &StyleChecker {
        &self.checker
    }

    /// Read a snapshot of the conversation history for a `(conv_id, persona_id)` bucket.
    pub async fn history_for(&self, conv_id: &str, persona_id: &str) -> Vec<ChatMessage> {
        let key = bucket_key(conv_id, persona_id);
        let guard = self.history.lock().await;
        guard.get(&key).cloned().unwrap_or_default()
    }

    /// Clear conversation history for a `(conv_id, persona_id)` bucket.
    pub async fn clear_history(&self, conv_id: &str, persona_id: &str) {
        let key = bucket_key(conv_id, persona_id);
        let mut guard = self.history.lock().await;
        guard.remove(&key);
    }

    /// Run one full bot turn:
    /// 1. Retrieve personal style samples via [`StyleRetriever`].
    /// 2. Assemble prompt messages (system prompt + style anchors + bucketed history + query).
    /// 3. Call [`LlmClient::chat`] and validate via [`StyleChecker::check`].
    /// 4. If validation fails, append the bad reply and feedback and retry up to `max_retries`.
    /// 5. Record the final `(query, reply)` pair in the `(conv_id, persona_id)` history bucket.
    pub async fn chat(&self, query: &str, conv_id: &str) -> Result<BotReply> {
        let key = bucket_key(conv_id, &self.persona.id);

        let prior_history = {
            let guard = self.history.lock().await;
            guard.get(&key).cloned().unwrap_or_default()
        };

        let result = self.draft(query, &prior_history).await?;
        {
            let mut guard = self.history.lock().await;
            let bucket = guard.entry(key).or_default();
            bucket.push(ChatMessage::user(query));
            bucket.push(ChatMessage::assistant(result.reply.clone()));
            let max_msgs = self.history_limit.saturating_mul(2);
            if max_msgs == 0 {
                bucket.clear();
            } else if bucket.len() > max_msgs {
                let drop_count = bucket.len() - max_msgs;
                bucket.drain(0..drop_count);
            }
        }

        Ok(result)
    }

    /// Generate and check a candidate without recording it as spoken. Channels that
    /// require delivery confirmation supply only their previously accepted turns.
    pub async fn draft(&self, query: &str, history: &[ChatMessage]) -> Result<BotReply> {
        let retrieved = self.retriever.retrieve(query, self.top_k);
        let mut messages = self.build_messages(query, &retrieved, history);

        let mut reply = String::new();
        let mut passed = false;
        let mut violations = Vec::new();
        let mut tries = 0;

        for attempt in 0..=self.max_retries {
            tries = attempt + 1;
            reply = self.llm.chat(&messages).await?;
            let check = self.checker.check(&reply, &retrieved);
            passed = check.passed;
            violations = check.violations;

            if passed {
                break;
            }

            if attempt < self.max_retries {
                messages.push(ChatMessage::assistant(reply.clone()));
                messages.push(ChatMessage::user(check.feedback));
            }
        }

        Ok(BotReply {
            reply,
            tries,
            passed,
            violations,
            retrieved_count: retrieved.len(),
        })
    }

    fn build_messages(
        &self,
        query: &str,
        retrieved: &[CorpusSample],
        history: &[ChatMessage],
    ) -> Vec<ChatMessage> {
        let mut messages = Vec::with_capacity(history.len() + 4);
        messages.push(ChatMessage::system(
            self.persona.render_system_prompt(self.retriever.len()),
        ));

        if !retrieved.is_empty() {
            let blocks = retrieved
                .iter()
                .enumerate()
                .map(|(idx, s)| format!("{}. {}", idx + 1, s.text))
                .collect::<Vec<_>>()
                .join("\n");
            let ref_prompt = format!(
                "下面是从个人历史发言里检索到的 {} 条风格参考片段（仅用于体会语气、用词和句长）。\n\
                 请不要照抄这些原句，而是结合当前对话重新组织自然回复：\n{blocks}",
                retrieved.len()
            );
            messages.push(ChatMessage::user(ref_prompt));
            messages.push(ChatMessage::assistant("知道了，我按这个语气自然回复，不照抄。"));
        }

        messages.extend(history.iter().cloned());
        messages.push(ChatMessage::user(query));
        messages
    }
}

fn bucket_key(conv_id: &str, persona_id: &str) -> (String, String) {
    let cid = conv_id.trim();
    let normalized_cid = if cid.is_empty() {
        "default".to_string()
    } else {
        cid.to_string()
    };
    (normalized_cid, persona_id.to_string())
}

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;

    use async_trait::async_trait;

    use super::*;

    struct MockLlm {
        replies: Mutex<VecDeque<String>>,
        calls: Mutex<Vec<Vec<ChatMessage>>>,
    }

    impl MockLlm {
        fn new(replies: impl IntoIterator<Item = &'static str>) -> Self {
            Self {
                replies: Mutex::new(replies.into_iter().map(str::to_string).collect()),
                calls: Mutex::new(Vec::new()),
            }
        }

        async fn recorded_calls(&self) -> Vec<Vec<ChatMessage>> {
            self.calls.lock().await.clone()
        }
    }

    #[async_trait]
    impl LlmClient for MockLlm {
        async fn chat(&self, messages: &[ChatMessage]) -> Result<String> {
            self.calls.lock().await.push(messages.to_vec());
            let next = self
                .replies
                .lock()
                .await
                .pop_front()
                .unwrap_or_else(|| "ok".to_string());
            Ok(next)
        }
    }

    fn sample_retriever() -> StyleRetriever {
        StyleRetriever::new(vec![
            CorpusSample::new("你明天去图书馆吗", "同学"),
            CorpusSample::new("早点去占个位置", "同学"),
            CorpusSample::new("直接部署到服务器上试试", "技术群"),
        ])
    }

    #[tokio::test]
    async fn chat_retries_with_feedback_after_ai_cliche_and_passes_second_try() {
        let llm = Arc::new(MockLlm::new([
            "作为AI，总而言之明天去图书馆是个非常好的选择！！！",
            "去啊，早点去占位置",
        ]));
        let persona = Persona::default_mimic();
        let checker = StyleChecker::from_persona(&persona);
        let bot = BotService::new(sample_retriever(), persona, checker, llm.clone());

        let result = bot.chat("明天要不要去图书馆", "conv_1").await.unwrap();
        assert_eq!(result.tries, 2);
        assert!(result.passed);
        assert!(result.violations.is_empty());
        assert_eq!(result.reply, "去啊，早点去占位置");
        assert!(result.retrieved_count >= 1);

        let calls = llm.recorded_calls().await;
        assert_eq!(calls.len(), 2);
        // Second attempt must include the failed assistant output and checker feedback.
        let second_call = &calls[1];
        assert!(
            second_call
                .iter()
                .any(|m| m.role == "user" && m.content.contains("不合格") && m.content.contains("AI 腔"))
        );

        // History should record only the clean final exchange under (conv_1, mimic).
        let hist = bot.history_for("conv_1", "mimic").await;
        assert_eq!(hist.len(), 2);
        assert_eq!(hist[0].role, "user");
        assert_eq!(hist[0].content, "明天要不要去图书馆");
        assert_eq!(hist[1].role, "assistant");
        assert_eq!(hist[1].content, "去啊，早点去占位置");
    }

    #[tokio::test]
    async fn chat_stops_after_max_retries_when_always_violating() {
        let llm = Arc::new(MockLlm::new([
            "总而言之不行",
            "首先，其次，最后",
            "作为AI我无法判断",
        ]));
        let persona = Persona::default_mimic();
        let checker = StyleChecker::from_persona(&persona);
        let bot = BotService::new(sample_retriever(), persona, checker, llm).with_max_retries(2);

        let result = bot.chat("怎么看这个事", "conv_2").await.unwrap();
        assert_eq!(result.tries, 3);
        assert!(!result.passed);
        assert!(!result.violations.is_empty());
        assert_eq!(result.reply, "作为AI我无法判断");
    }

    #[tokio::test]
    async fn history_is_isolated_by_conv_id_and_persona_id() {
        let llm = Arc::new(MockLlm::new(["嗯", "好", "在"]));
        let persona = Persona::default_mimic();
        let checker = StyleChecker::from_persona(&persona);
        let mut bot = BotService::new(sample_retriever(), persona, checker, llm);

        bot.chat("在吗", "room_a").await.unwrap();
        bot.chat("吃了吗", "room_b").await.unwrap();
        bot.set_persona(Persona::default_listener());
        bot.chat("今天有点累", "room_a").await.unwrap();

        assert_eq!(bot.history_for("room_a", "mimic").await.len(), 2);
        assert_eq!(bot.history_for("room_b", "mimic").await.len(), 2);
        assert_eq!(bot.history_for("room_a", "listener").await.len(), 2);
        assert!(bot.history_for("room_b", "listener").await.is_empty());
    }
}
