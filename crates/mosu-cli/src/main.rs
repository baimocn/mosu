//! Mosu CLI entrypoint (`clap` v4 derive) wiring all workspace crates.

mod agent_wechat;
mod commands;
mod config;
mod format;

use std::path::PathBuf;
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use mosu_source_qqnt::DEFAULT_ALLOW_MISMATCH;

use crate::format::OutputFormat;

/// Default local HTTP dispatch server port (`127.0.0.1`).
pub const DEFAULT_DISPATCH_PORT: u16 = 18790;

/// Platform filter shared across query, sync, and analytics subcommands.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum SourceFilterArg {
    /// Query or sync all configured platforms.
    #[default]
    All,
    /// WeChat PC/Linux data source.
    Wechat,
    /// QQ NT data source.
    Qqnt,
}

/// Export file format for `mosu export`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, ValueEnum)]
pub enum ExportFormatArg {
    #[default]
    Html,
    Json,
    Csv,
    Txt,
}

/// Mosu cross-platform IM archive, analytics, AI butler, digital twin bot, and MCP CLI.
#[derive(Debug, Parser)]
#[command(
    name = "mosu",
    version,
    about = "Mosu cross-platform IM archive, read-only SQL analytics, AI butler, and MCP CLI"
)]
pub struct Cli {
    /// Output format (`json`, `jsonl`, `table`, `csv`, `markdown`).
    #[arg(long, short = 'f', global = true, value_enum, default_value_t = OutputFormat::Table)]
    pub format: OutputFormat,

    /// Override path to `config.json` (defaults to `$MOSU_HOME/config.json` or `~/.mosu/config.json`).
    #[arg(long, global = true, env = "MOSU_CONFIG")]
    pub config: Option<PathBuf>,

    /// Override path to the unified FTS5 SQLite index database.
    #[arg(long, global = true, env = "MOSU_INDEX")]
    pub index: Option<PathBuf>,

    #[command(subcommand)]
    pub command: Commands,
}

/// Top-level `mosu` subcommands.
#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Initialize or update `~/.mosu/config.json` (WeChat / QQ NT paths, keys, LLM, dispatch token).
    Init {
        /// WeChat data directory or database path.
        #[arg(long)]
        db_path: Option<String>,
        /// WeChat SQLCipher 4 raw 64-char hex key.
        #[arg(long)]
        key_hex: Option<String>,
        /// WeChat SQLCipher 4 passphrase.
        #[arg(long)]
        passphrase: Option<String>,
        /// WeChat V2 image AES-128 hex key (32 hex chars).
        #[arg(long)]
        img_key_hex: Option<String>,
        /// QQ NT `nt_msg.db` path.
        #[arg(long)]
        qqnt_db_path: Option<String>,
        /// QQ NT SQLCipher key or passphrase.
        #[arg(long)]
        qqnt_key: Option<String>,
        /// Unified FTS5 SQLite index path.
        #[arg(long)]
        index_path: Option<String>,
        /// OpenAI-compatible LLM base URL.
        #[arg(long)]
        llm_base_url: Option<String>,
        /// OpenAI-compatible LLM API key.
        #[arg(long)]
        llm_api_key: Option<String>,
        /// Default LLM model name.
        #[arg(long)]
        llm_model: Option<String>,
        /// Local `127.0.0.1` dispatch server bearer token.
        #[arg(long)]
        dispatch_token: Option<String>,
    },

    /// Manage and verify SQLCipher database keys.
    Key {
        #[command(subcommand)]
        action: KeyCommands,
    },

    /// QQ NT database discovery, inspection, verification, and decryption.
    Qq {
        #[command(subcommand)]
        action: QqCommands,
    },

    /// Unified cross-platform FTS5 index synchronization and schema inspection.
    Index {
        #[command(subcommand)]
        action: IndexCommands,
    },

    /// List chat sessions from the unified index.
    Sessions {
        /// Platform filter (`all`, `wechat`, `qqnt`).
        #[arg(long, value_enum, default_value_t = SourceFilterArg::All)]
        source: SourceFilterArg,
        /// Maximum number of sessions to return.
        #[arg(long, default_value_t = 50)]
        limit: usize,
    },

    /// Query chat messages from the unified index.
    Messages {
        /// Filter by session ID.
        #[arg(long)]
        session: Option<String>,
        /// Platform filter (`all`, `wechat`, `qqnt`).
        #[arg(long, value_enum, default_value_t = SourceFilterArg::All)]
        source: SourceFilterArg,
        /// Start timestamp (inclusive, Unix milliseconds).
        #[arg(long)]
        start_ts: Option<i64>,
        /// End timestamp (inclusive, Unix milliseconds).
        #[arg(long)]
        end_ts: Option<i64>,
        /// Maximum number of messages to return.
        #[arg(long, default_value_t = 50)]
        limit: usize,
        /// Pagination offset.
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },

    /// Full-text search across unified WeChat & QQ NT messages.
    Search {
        /// Search keyword or phrase.
        keyword: String,
        /// Filter by session ID.
        #[arg(long)]
        session: Option<String>,
        /// Platform filter (`all`, `wechat`, `qqnt`).
        #[arg(long, value_enum, default_value_t = SourceFilterArg::All)]
        source: SourceFilterArg,
        /// Start timestamp (inclusive, Unix milliseconds).
        #[arg(long)]
        start_ts: Option<i64>,
        /// End timestamp (inclusive, Unix milliseconds).
        #[arg(long)]
        end_ts: Option<i64>,
        /// Maximum number of hits to return.
        #[arg(long, default_value_t = 20)]
        limit: usize,
        /// Pagination offset.
        #[arg(long, default_value_t = 0)]
        offset: usize,
    },

    /// Execute hardware-enforced read-only SQL against the unified index (`ReadOnlySqlSandbox`).
    Sql {
        /// Read-only SQL query (`SELECT` / `WITH` only; mutations are strictly blocked).
        query: String,
        /// Maximum rows returned before truncation.
        #[arg(long, default_value_t = 100)]
        max_rows: usize,
    },

    /// Offline cross-platform chat statistics, top sessions, time distribution, and keywords.
    Stats {
        /// Platform filter (`all`, `wechat`, `qqnt`).
        #[arg(long, value_enum, default_value_t = SourceFilterArg::All)]
        source: SourceFilterArg,
        /// Optional session ID for time distribution & keyword extraction.
        #[arg(long)]
        session: Option<String>,
        /// Top N sessions / keywords to compute.
        #[arg(long, default_value_t = 10)]
        top: usize,
    },

    /// Build an offline user profile or contact interaction profile.
    Profile {
        /// Optional session ID to profile a specific contact (omit for self user profile).
        #[arg(long)]
        session: Option<String>,
        /// Maximum recent messages to analyze.
        #[arg(long, default_value_t = 5000)]
        limit: usize,
    },

    /// Export chat messages to HTML, JSON, CSV, or TXT (with optional incremental state).
    Export {
        /// Optional session ID to export.
        #[arg(long)]
        session: Option<String>,
        /// Platform filter (`all`, `wechat`, `qqnt`).
        #[arg(long, value_enum, default_value_t = SourceFilterArg::All)]
        source: SourceFilterArg,
        /// Output file path.
        #[arg(long, short = 'o')]
        out: PathBuf,
        /// Export file format (`html`, `json`, `csv`, `txt`).
        #[arg(long = "export-format", value_enum, default_value_t = ExportFormatArg::Html)]
        export_format: ExportFormatArg,
        /// Custom document title.
        #[arg(long)]
        title: Option<String>,
        /// Maximum number of messages to export.
        #[arg(long, default_value_t = 10_000)]
        limit: usize,
        /// Optional incremental export state JSON file.
        #[arg(long)]
        state_file: Option<PathBuf>,
    },

    /// AI butler agent commands (`ask`, `runs`).
    Agent {
        #[command(subcommand)]
        action: AgentCommands,
    },

    /// Digital twin bot commands (`chat`, `personas`).
    Bot {
        #[command(subcommand)]
        action: BotCommands,
    },

    /// WeChat iLink status and personal Agent WeChat channel.
    Wechat {
        #[command(subcommand)]
        action: WeChatCommands,
    },

    /// Local `127.0.0.1` HTTP dispatch server & client controls.
    Dispatch {
        #[command(subcommand)]
        action: DispatchCommands,
    },

    /// Start the stdio JSON-RPC 2.0 Model Context Protocol (MCP) server.
    Mcp,
}

#[derive(Debug, Subcommand)]
pub enum KeyCommands {
    /// Verify a SQLCipher database key against page 1 HMAC and SQLite header.
    Verify {
        /// Encrypted database file path (falls back to `db_path` in config).
        #[arg(long)]
        db: Option<PathBuf>,
        /// Key hex or passphrase (falls back to `key_hex` / `passphrase` in config).
        #[arg(long)]
        key: Option<String>,
        /// Cipher preset name (`wechat-pc-4.x` or `qqnt`).
        #[arg(long, default_value = "wechat-pc-4.x")]
        spec: String,
    },
    /// Import a passphrase or 64-char raw hex key into `config.json`.
    ImportPassphrase {
        /// Passphrase or raw 64-char hex key.
        passphrase: String,
        /// Optional database path to save and/or verify against.
        #[arg(long)]
        db: Option<PathBuf>,
        /// Verify the key against `--db` before saving.
        #[arg(long)]
        verify: bool,
        /// Cipher preset name used when `--verify` is set.
        #[arg(long, default_value = "wechat-pc-4.x")]
        spec: String,
    },
}

#[derive(Debug, Subcommand)]
pub enum QqCommands {
    /// Locate QQ NT `nt_msg.db` files on disk (ranked largest first).
    Locate {
        /// Optional root directory to search instead of OS default QQ NT locations.
        #[arg(long)]
        root: Option<PathBuf>,
    },
    /// Inspect the 1024-byte QQ NT wrapper header and salt metadata.
    Info {
        /// Path to `nt_msg.db` (falls back to `qqnt_db_path` in config).
        #[arg(long)]
        db: Option<PathBuf>,
    },
    /// Verify a QQ NT key/passphrase against `nt_msg.db` page 1.
    Verify {
        /// Path to `nt_msg.db` (falls back to `qqnt_db_path` in config).
        #[arg(long)]
        db: Option<PathBuf>,
        /// QQ NT key or passphrase (falls back to `qqnt_key` in config).
        #[arg(long)]
        key: Option<String>,
    },
    /// Decrypt an encrypted QQ NT `nt_msg.db` to a plaintext SQLite file.
    Unlock {
        /// Path to encrypted `nt_msg.db` (falls back to `qqnt_db_path` in config).
        #[arg(long)]
        db: Option<PathBuf>,
        /// QQ NT key or passphrase (falls back to `qqnt_key` in config).
        #[arg(long)]
        key: Option<String>,
        /// Destination plaintext SQLite file path.
        #[arg(long, short = 'o')]
        out: PathBuf,
        /// Maximum allowed per-page HMAC mismatches.
        #[arg(long, default_value_t = DEFAULT_ALLOW_MISMATCH)]
        allow_mismatch: usize,
    },
}

#[derive(Debug, Subcommand)]
pub enum IndexCommands {
    /// Sync WeChat and/or QQ NT data sources into the unified FTS5 SQLite index.
    Sync {
        /// Platform to sync (`all`, `wechat`, `qqnt`).
        #[arg(long, value_enum, default_value_t = SourceFilterArg::All)]
        source: SourceFilterArg,
        /// Override WeChat data directory.
        #[arg(long)]
        wechat_dir: Option<PathBuf>,
        /// Override WeChat SQLCipher key or passphrase.
        #[arg(long)]
        wechat_key: Option<String>,
        /// Override QQ NT `nt_msg.db` path.
        #[arg(long)]
        qqnt_db: Option<PathBuf>,
        /// Override QQ NT key or passphrase.
        #[arg(long)]
        qqnt_key: Option<String>,
        /// Force a full re-sync instead of incremental resume.
        #[arg(long)]
        full: bool,
    },
    /// Display the read-only SQLite schema exposed to AI and SQL queries.
    Schema,
}

#[derive(Debug, Subcommand)]
pub enum AgentCommands {
    /// Ask the read-only IM butler agent a question.
    Ask {
        /// Natural-language question for the agent.
        question: String,
        /// Override LLM base URL.
        #[arg(long)]
        base_url: Option<String>,
        /// Override LLM API key.
        #[arg(long)]
        api_key: Option<String>,
        /// Override collection/primary LLM model.
        #[arg(long)]
        model: Option<String>,
        /// Optional distinct write/review stage model for cross-model verification.
        #[arg(long)]
        write_model: Option<String>,
        /// Maximum ReAct tool-calling steps.
        #[arg(long, default_value_t = 12)]
        max_steps: usize,
        /// Do not persist this run to the local RunStore.
        #[arg(long)]
        no_persist: bool,
    },
    /// List persisted agent runs or inspect a specific run by ID.
    Runs {
        /// Optional run ID to inspect in full detail.
        #[arg(long)]
        id: Option<String>,
        /// Maximum number of recent runs to list.
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
}

#[derive(Debug, Subcommand)]
pub enum BotCommands {
    /// Send a single chat turn to the digital twin bot.
    Chat {
        /// Incoming user message.
        message: String,
        /// Built-in persona ID (`mimic`, `listener`, `comforter`, `analyst`) or JSON file path.
        #[arg(long, default_value = "mimic")]
        persona: String,
        /// Optional JSONL personal style corpus path.
        #[arg(long)]
        corpus: Option<PathBuf>,
        /// Conversation bucket ID.
        #[arg(long, default_value = "cli")]
        conv_id: String,
        /// Override LLM base URL.
        #[arg(long)]
        base_url: Option<String>,
        /// Override LLM API key.
        #[arg(long)]
        api_key: Option<String>,
        /// Override LLM model.
        #[arg(long)]
        model: Option<String>,
        /// Maximum style-checker rewrite retries.
        #[arg(long, default_value_t = 2)]
        max_retries: usize,
    },
    /// List built-in (and optional custom JSON file) bot personas.
    Personas {
        /// Optional JSON file containing additional persona definitions.
        #[arg(long)]
        file: Option<PathBuf>,
    },
}

#[derive(Debug, Subcommand)]
pub enum WeChatCommands {
    /// Control the separate Agent WeChat personal account channel.
    Agent {
        #[command(subcommand)]
        action: agent_wechat::Action,
    },
    /// Inspect WeChat iLink bot heartbeat liveness and cursor persistence state.
    Status {
        /// Override WeChat bot state directory (defaults to `$MOSU_HOME/wechat_bot`).
        #[arg(long)]
        state_dir: Option<PathBuf>,
        /// Maximum heartbeat age in seconds before considering the bot offline.
        #[arg(long, default_value_t = 60)]
        max_age: u64,
    },
}

#[derive(Debug, Subcommand)]
pub enum DispatchCommands {
    /// Start the local `127.0.0.1` HTTP/1.1 + NDJSON dispatch server.
    Serve {
        /// Loopback TCP port to bind on `127.0.0.1`.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token (or `MOSU_DISPATCH_TOKEN` / config `dispatch_token`).
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
        /// Override LLM base URL.
        #[arg(long)]
        base_url: Option<String>,
        /// Override LLM API key.
        #[arg(long)]
        api_key: Option<String>,
        /// Override LLM model.
        #[arg(long)]
        model: Option<String>,
        /// Optional distinct write/review stage model.
        #[arg(long)]
        write_model: Option<String>,
        /// Optional NDJSON journal persistence path.
        #[arg(long)]
        journal_path: Option<PathBuf>,
    },
    /// Submit a task immediately (`POST /dispatch/send`, rejects with BUSY if running).
    Send {
        /// Question or task prompt.
        question: String,
        /// Local dispatch server port.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token.
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
    },
    /// Enqueue a task to run after the active task finishes (`POST /dispatch/queue`).
    Queue {
        /// Question or task prompt.
        question: String,
        /// Local dispatch server port.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token.
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
    },
    /// Inject mid-flight steering guidance into the running task (`POST /dispatch/steer`).
    Steer {
        /// Steering instruction.
        instruction: String,
        /// Local dispatch server port.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token.
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
    },
    /// Cooperatively cancel the currently running task (`POST /dispatch/stop`).
    Stop {
        /// Local dispatch server port.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token.
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
    },
    /// Fetch recent completed conclusions (`GET /dispatch/tail`).
    Tail {
        /// Maximum tail entries to retrieve.
        #[arg(long, default_value_t = 10)]
        limit: usize,
        /// Local dispatch server port.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token.
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
    },
    /// Replay and/or follow live NDJSON dispatch events (`GET /dispatch/stream`).
    Stream {
        /// Replay events strictly after this monotonic sequence number.
        #[arg(long, default_value_t = 0)]
        since: u64,
        /// Keep streaming live events after replaying backlog.
        #[arg(long)]
        follow: bool,
        /// Optional run ID filter.
        #[arg(long)]
        run_id: Option<String>,
        /// Local dispatch server port.
        #[arg(long, default_value_t = DEFAULT_DISPATCH_PORT)]
        port: u16,
        /// Bearer authentication token.
        #[arg(long, env = "MOSU_DISPATCH_TOKEN")]
        token: Option<String>,
    },
}

#[tokio::main]
async fn main() -> ExitCode {
    let cli = Cli::parse();
    match commands::run(cli).await {
        Ok(Some(out)) => {
            if !out.is_empty() {
                println!("{out}");
            }
            ExitCode::SUCCESS
        }
        Ok(None) => ExitCode::SUCCESS,
        Err(err) => {
            eprintln!("error: {err}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use clap::Parser;

    use super::*;

    #[test]
    fn test_parse_init_and_global_flags() {
        let cli = Cli::try_parse_from([
            "mosu",
            "--format",
            "json",
            "init",
            "--db-path",
            "/data/wechat",
            "--qqnt-db-path",
            "/data/qq/nt_msg.db",
            "--llm-model",
            "deepseek-chat",
            "--dispatch-token",
            "tok_123",
        ])
        .expect("parse init");

        assert_eq!(cli.format, OutputFormat::Json);
        match cli.command {
            Commands::Init {
                db_path,
                qqnt_db_path,
                llm_model,
                dispatch_token,
                ..
            } => {
                assert_eq!(db_path.as_deref(), Some("/data/wechat"));
                assert_eq!(qqnt_db_path.as_deref(), Some("/data/qq/nt_msg.db"));
                assert_eq!(llm_model.as_deref(), Some("deepseek-chat"));
                assert_eq!(dispatch_token.as_deref(), Some("tok_123"));
            }
            other => panic!("unexpected command: {other:?}"),
        }
    }

    #[test]
    fn test_parse_key_and_qq_subcommands() {
        let kv = Cli::try_parse_from([
            "mosu",
            "key",
            "verify",
            "--db",
            "/tmp/msg.db",
            "--key",
            "secret",
            "--spec",
            "wechat-pc-4.x",
        ])
        .expect("parse key verify");
        assert!(matches!(
            kv.command,
            Commands::Key {
                action: KeyCommands::Verify { .. }
            }
        ));

        let ki = Cli::try_parse_from([
            "mosu",
            "key",
            "import-passphrase",
            "my_pass",
            "--verify",
            "--db",
            "/tmp/msg.db",
        ])
        .expect("parse key import-passphrase");
        assert!(matches!(
            ki.command,
            Commands::Key {
                action: KeyCommands::ImportPassphrase { verify: true, .. }
            }
        ));

        let ql = Cli::try_parse_from(["mosu", "qq", "locate", "--root", "/tmp/qq"])
            .expect("parse qq locate");
        assert!(matches!(
            ql.command,
            Commands::Qq {
                action: QqCommands::Locate { .. }
            }
        ));

        let qi = Cli::try_parse_from(["mosu", "qq", "info", "--db", "/tmp/nt_msg.db"])
            .expect("parse qq info");
        assert!(matches!(
            qi.command,
            Commands::Qq {
                action: QqCommands::Info { .. }
            }
        ));

        let qv = Cli::try_parse_from([
            "mosu",
            "qq",
            "verify",
            "--db",
            "/tmp/nt_msg.db",
            "--key",
            "Z68aUxXXabcd1234",
        ])
        .expect("parse qq verify");
        assert!(matches!(
            qv.command,
            Commands::Qq {
                action: QqCommands::Verify { .. }
            }
        ));

        let qu = Cli::try_parse_from([
            "mosu",
            "qq",
            "unlock",
            "--db",
            "/tmp/nt_msg.db",
            "--key",
            "Z68aUxXXabcd1234",
            "-o",
            "/tmp/plain.db",
            "--allow-mismatch",
            "2",
        ])
        .expect("parse qq unlock");
        assert!(matches!(
            qu.command,
            Commands::Qq {
                action: QqCommands::Unlock {
                    allow_mismatch: 2,
                    ..
                }
            }
        ));
    }

    #[test]
    fn test_parse_index_query_analytics_and_export() {
        let sync = Cli::try_parse_from(["mosu", "index", "sync", "--source", "qqnt", "--full"])
            .expect("parse index sync");
        assert!(matches!(
            sync.command,
            Commands::Index {
                action: IndexCommands::Sync {
                    source: SourceFilterArg::Qqnt,
                    full: true,
                    ..
                }
            }
        ));

        let schema = Cli::try_parse_from(["mosu", "--format", "markdown", "index", "schema"])
            .expect("parse index schema");
        assert_eq!(schema.format, OutputFormat::Markdown);
        assert!(matches!(
            schema.command,
            Commands::Index {
                action: IndexCommands::Schema
            }
        ));

        let sessions =
            Cli::try_parse_from(["mosu", "sessions", "--source", "wechat", "--limit", "15"])
                .expect("parse sessions");
        assert!(matches!(
            sessions.command,
            Commands::Sessions {
                source: SourceFilterArg::Wechat,
                limit: 15
            }
        ));

        let msgs = Cli::try_parse_from([
            "mosu",
            "messages",
            "--session",
            "wxid_alice",
            "--limit",
            "30",
            "--offset",
            "10",
        ])
        .expect("parse messages");
        assert!(matches!(
            msgs.command,
            Commands::Messages {
                limit: 30,
                offset: 10,
                ..
            }
        ));

        let search = Cli::try_parse_from([
            "mosu",
            "--format",
            "jsonl",
            "search",
            "分布式架构",
            "--limit",
            "5",
        ])
        .expect("parse search");
        assert_eq!(search.format, OutputFormat::Jsonl);
        assert!(matches!(search.command, Commands::Search { limit: 5, .. }));

        let sql = Cli::try_parse_from([
            "mosu",
            "--format",
            "csv",
            "sql",
            "SELECT COUNT(*) FROM unified_messages",
            "--max-rows",
            "25",
        ])
        .expect("parse sql");
        assert_eq!(sql.format, OutputFormat::Csv);
        assert!(matches!(sql.command, Commands::Sql { max_rows: 25, .. }));

        let stats = Cli::try_parse_from(["mosu", "stats", "--top", "20"]).expect("parse stats");
        assert!(matches!(stats.command, Commands::Stats { top: 20, .. }));

        let prof = Cli::try_parse_from(["mosu", "profile", "--session", "wxid_alice"])
            .expect("parse profile");
        assert!(matches!(prof.command, Commands::Profile { .. }));

        let exp = Cli::try_parse_from([
            "mosu",
            "export",
            "--session",
            "wxid_alice",
            "-o",
            "/tmp/chat.html",
            "--export-format",
            "html",
        ])
        .expect("parse export");
        assert!(matches!(
            exp.command,
            Commands::Export {
                export_format: ExportFormatArg::Html,
                ..
            }
        ));
    }

    #[test]
    fn test_parse_agent_bot_wechat_dispatch_and_mcp() {
        let ask = Cli::try_parse_from([
            "mosu",
            "agent",
            "ask",
            "统计今年聊天记录",
            "--model",
            "deepseek-chat",
            "--write-model",
            "claude-sonnet-4",
        ])
        .expect("parse agent ask");
        assert!(matches!(
            ask.command,
            Commands::Agent {
                action: AgentCommands::Ask { .. }
            }
        ));

        let runs =
            Cli::try_parse_from(["mosu", "agent", "runs", "--limit", "5"]).expect("parse runs");
        assert!(matches!(
            runs.command,
            Commands::Agent {
                action: AgentCommands::Runs { limit: 5, .. }
            }
        ));

        let bot_chat = Cli::try_parse_from([
            "mosu",
            "bot",
            "chat",
            "晚上吃啥",
            "--persona",
            "listener",
        ])
        .expect("parse bot chat");
        assert!(matches!(
            bot_chat.command,
            Commands::Bot {
                action: BotCommands::Chat { .. }
            }
        ));

        let personas =
            Cli::try_parse_from(["mosu", "bot", "personas"]).expect("parse bot personas");
        assert!(matches!(
            personas.command,
            Commands::Bot {
                action: BotCommands::Personas { .. }
            }
        ));

        let wx = Cli::try_parse_from(["mosu", "wechat", "status", "--max-age", "30"])
            .expect("parse wechat status");
        assert!(matches!(
            wx.command,
            Commands::Wechat {
                action: WeChatCommands::Status { max_age: 30, .. }
            }
        ));

        for args in [
            vec!["mosu", "dispatch", "serve", "--port", "18790", "--token", "t"],
            vec!["mosu", "dispatch", "send", "hello", "--token", "t"],
            vec!["mosu", "dispatch", "queue", "next", "--token", "t"],
            vec!["mosu", "dispatch", "steer", "focus", "--token", "t"],
            vec!["mosu", "dispatch", "stop", "--token", "t"],
            vec!["mosu", "dispatch", "tail", "--limit", "5", "--token", "t"],
            vec![
                "mosu", "dispatch", "stream", "--since", "10", "--follow", "--token", "t",
            ],
        ] {
            let parsed = Cli::try_parse_from(&args)
                .unwrap_or_else(|e| panic!("failed to parse {args:?}: {e}"));
            assert!(matches!(parsed.command, Commands::Dispatch { .. }));
        }

        let mcp = Cli::try_parse_from(["mosu", "mcp"]).expect("parse mcp");
        assert!(matches!(mcp.command, Commands::Mcp));
    }
}
