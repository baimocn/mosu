//! Digital twin bot: personal corpus RAG, persona style, AI-tone checker, and auto-rewrite.

pub mod checker;
pub mod corpus;
pub mod llm;
pub mod persona;
pub mod service;

pub const CRATE_NAME: &str = "mosu-bot";

pub use checker::{CheckResult, DEFAULT_BANNED_PHRASES, DEFAULT_COPY_THRESHOLD, StyleChecker};
pub use corpus::{
    CorpusSample, DEFAULT_CORPUS_MAX_CHARS, StyleRetriever, load_corpus, load_corpus_from_str,
};
pub use llm::{ChatMessage, LlmClient, OpenAiCompatClient};
pub use persona::{Persona, load_personas_from_json_file};
pub use service::{
    BotReply, BotService, DEFAULT_HISTORY_TURNS, DEFAULT_MAX_RETRIES, DEFAULT_TOP_K,
};
