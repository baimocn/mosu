//! Subcommand execution handlers wired to all `mosu-*` workspace crates.

use std::fs;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use mosu_agent::{AgentEngine, AgentToolBox, AskOptions, OpenAiAgentLlm, RunStore};
use mosu_analytics::{AnalyticsEngine, ExportFormat, ExportState, export_messages};
use mosu_bot::{
    BotService, OpenAiCompatClient, Persona, StyleChecker, StyleRetriever, load_corpus,
    load_personas_from_json_file,
};
use mosu_channels::{
    AgentEngineExecutor, DispatchCoordinator, DispatchJournal, DispatchServer, ILinkConfig,
    is_alive, load_cursor_state,
};
use mosu_crypto::{parse_key, spec_by_name, verify_key};
use mosu_index::{IndexStore, ReadOnlySqlSandbox};
use mosu_mcp::McpServer;
use mosu_model::{MosuError, Result, SearchQuery, SourceKind};
use mosu_source_qqnt::{
    QqNtConfig, QqNtDataSource, info as qq_info, locate as qq_locate, unlock as qq_unlock,
    verify as qq_verify,
};
use mosu_source_wechat::{WeChatConfig, WeChatDataSource};
use serde_json::{Value, json};

use crate::config::{
    LlmConfig, MosuConfig, default_config_path, default_runs_dir, default_wechat_bot_dir,
};
use crate::format::{OutputFormat, render_rows, render_serializable, render_value};
use crate::{
    AgentCommands, BotCommands, Cli, Commands, DispatchCommands, ExportFormatArg, IndexCommands,
    KeyCommands, QqCommands, SourceFilterArg, WeChatCommands,
};

/// Top-level command dispatcher returning the rendered output string (if any).
pub async fn run(cli: Cli) -> Result<Option<String>> {
    let config_path = cli.config.clone().unwrap_or_else(default_config_path);
    let format = cli.format;
    let index_override = cli.index.as_deref();

    match cli.command {
        Commands::Init {
            db_path,
            key_hex,
            passphrase,
            img_key_hex,
            qqnt_db_path,
            qqnt_key,
            index_path,
            llm_base_url,
            llm_api_key,
            llm_model,
            dispatch_token,
        } => {
            let mut cfg = MosuConfig::load_from(&config_path)?;
            if let Some(v) = db_path {
                cfg.db_path = Some(v);
            }
            if let Some(v) = key_hex {
                cfg.key_hex = Some(v);
            }
            if let Some(v) = passphrase {
                cfg.passphrase = Some(v);
            }
            if let Some(v) = img_key_hex {
                cfg.img_key_hex = Some(v);
            }
            if let Some(v) = qqnt_db_path {
                cfg.qqnt_db_path = Some(v);
            }
            if let Some(v) = qqnt_key {
                cfg.qqnt_key = Some(v);
            }
            if let Some(v) = index_path {
                cfg.index_path = Some(v);
            }
            if llm_base_url.is_some() || llm_api_key.is_some() || llm_model.is_some() {
                let llm = cfg.llm.get_or_insert_with(LlmConfig::default);
                if let Some(v) = llm_base_url {
                    llm.base_url = Some(v);
                }
                if let Some(v) = llm_api_key {
                    llm.api_key = Some(v);
                }
                if let Some(v) = llm_model {
                    llm.model = Some(v);
                }
            }
            if let Some(v) = dispatch_token {
                cfg.dispatch_token = Some(v);
            }
            cfg.save_to(&config_path)?;
            let summary = cfg.redacted_summary(&config_path);
            Ok(Some(render_value(&summary, format)))
        }

        Commands::Key { action } => handle_key(action, &config_path, format),
        Commands::Qq { action } => handle_qq(action, &config_path, format),
        Commands::Index { action } => handle_index(action, &config_path, index_override, format),

        Commands::Sessions { source, limit } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let toolbox = AgentToolBox::open(&idx)?;
            let (sessions, _ev) = toolbox.list_sessions(limit, source.into_source_kind())?;
            Ok(Some(render_serializable(&sessions, format)?))
        }

        Commands::Messages {
            session,
            source,
            start_ts,
            end_ts,
            limit,
            offset,
        } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let store = IndexStore::open(&idx)?;
            let query = SearchQuery {
                keyword: String::new(),
                source: source.into_source_kind(),
                session_id: session,
                start_ts_ms: start_ts,
                end_ts_ms: end_ts,
                kinds: Vec::new(),
                limit,
                offset,
            };
            let result = store.search(&query)?;
            let messages: Vec<_> = result.hits.into_iter().map(|h| h.message).collect();
            Ok(Some(render_serializable(&messages, format)?))
        }

        Commands::Search {
            keyword,
            session,
            source,
            start_ts,
            end_ts,
            limit,
            offset,
        } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let store = IndexStore::open(&idx)?;
            let query = SearchQuery {
                keyword,
                source: source.into_source_kind(),
                session_id: session,
                start_ts_ms: start_ts,
                end_ts_ms: end_ts,
                kinds: Vec::new(),
                limit,
                offset,
            };
            let result = store.search(&query)?;
            if format == OutputFormat::Json {
                Ok(Some(render_serializable(&result, format)?))
            } else {
                let rows: Vec<Value> = result
                    .hits
                    .into_iter()
                    .map(|h| {
                        json!({
                            "source": h.message.source.as_str(),
                            "session_id": h.message.session_id,
                            "id": h.message.id,
                            "timestamp_ms": h.message.timestamp_ms,
                            "sender": h.message.sender_name,
                            "content": h.snippet.unwrap_or(h.message.content),
                            "score": h.score,
                        })
                    })
                    .collect();
                Ok(Some(render_value(&Value::Array(rows), format)))
            }
        }

        Commands::Sql { query, max_rows } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let sandbox = ReadOnlySqlSandbox::open(&idx)?;
            let res = sandbox.execute_readonly_sql(&query, max_rows)?;
            if format == OutputFormat::Json {
                Ok(Some(render_serializable(&res, format)?))
            } else {
                Ok(Some(render_rows(&res.columns, &res.rows, format)))
            }
        }

        Commands::Stats {
            source,
            session,
            top,
        } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let engine = AnalyticsEngine::open(&idx)?;
            let src = source.into_source_kind();
            let overview = engine.overview(src)?;
            let top_sessions = engine.top_sessions(top, src)?;
            let time_dist = engine.time_distribution(session.as_deref(), src)?;
            let keywords = engine.top_keywords(session.as_deref(), top)?;
            let payload = json!({
                "overview": overview,
                "top_sessions": top_sessions,
                "time_distribution": time_dist,
                "top_keywords": keywords,
            });
            Ok(Some(render_value(&payload, format)))
        }

        Commands::Profile { session, limit } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let toolbox = AgentToolBox::open(&idx)?;
            if let Some(session_id) = session {
                let (profile, _ev) = toolbox.contact_profile(&session_id, limit)?;
                Ok(Some(render_serializable(&profile, format)?))
            } else {
                let (profile, _ev) = toolbox.user_profile(limit)?;
                Ok(Some(render_serializable(&profile, format)?))
            }
        }

        Commands::Export {
            session,
            source,
            out,
            export_format,
            title,
            limit,
            state_file,
        } => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let store = IndexStore::open(&idx)?;
            let query = SearchQuery {
                keyword: String::new(),
                source: source.into_source_kind(),
                session_id: session.clone(),
                start_ts_ms: None,
                end_ts_ms: None,
                kinds: Vec::new(),
                limit,
                offset: 0,
            };
            let result = store.search(&query)?;
            let mut messages: Vec<_> = result.hits.into_iter().map(|h| h.message).collect();
            messages.sort_by_key(|m| m.timestamp_ms);

            let chat_title = title
                .or_else(|| session.clone())
                .unwrap_or_else(|| "mosu_export".to_string());
            let exp_fmt = match export_format {
                ExportFormatArg::Html => ExportFormat::Html,
                ExportFormatArg::Json => ExportFormat::Json,
                ExportFormatArg::Csv => ExportFormat::Csv,
                ExportFormatArg::Txt => ExportFormat::Txt,
            };

            let report = if let Some(state_path) = state_file {
                let mut state = ExportState::load(&state_path)?;
                let session_key = session.as_deref().unwrap_or("__all__");
                let rep = state.export_incremental(
                    session_key,
                    &chat_title,
                    &messages,
                    exp_fmt,
                    &out,
                )?;
                state.save(&state_path)?;
                rep
            } else {
                export_messages(&messages, &chat_title, exp_fmt, &out)?
            };
            Ok(Some(render_serializable(&report, format)?))
        }

        Commands::Agent { action } => {
            handle_agent(action, &config_path, index_override, format).await
        }
        Commands::Bot { action } => handle_bot(action, &config_path, format).await,
        Commands::Wechat { action } => handle_wechat(action, &config_path, format).await,
        Commands::Dispatch { action } => {
            handle_dispatch(action, &config_path, index_override, format).await
        }
        Commands::Mcp => {
            let cfg = MosuConfig::load_from(&config_path)?;
            let idx = cfg.effective_index_path(index_override);
            let server = McpServer::open(&idx)?;
            let stdin = io::stdin();
            let stdout = io::stdout();
            server.serve_stdio(stdin.lock(), stdout.lock())?;
            Ok(None)
        }
    }
}

fn handle_key(action: KeyCommands, config_path: &Path, format: OutputFormat) -> Result<Option<String>> {
    let mut cfg = MosuConfig::load_from(config_path)?;
    match action {
        KeyCommands::Verify { db, key, spec } => {
            let db_path = db
                .or_else(|| cfg.db_path.clone().map(PathBuf::from))
                .ok_or_else(|| {
                    MosuError::InvalidArgument(
                        "missing --db path (and db_path not set in config.json)".to_string(),
                    )
                })?;
            let key_str = key
                .or_else(|| cfg.effective_wechat_key().map(String::from))
                .ok_or_else(|| {
                    MosuError::InvalidArgument(
                        "missing --key (and key_hex/passphrase not set in config.json)".to_string(),
                    )
                })?;
            let parsed_key = parse_key(&key_str).map_err(|e| MosuError::Crypto(e.to_string()))?;
            let cipher_spec = spec_by_name(&spec).map_err(|e| MosuError::Crypto(e.to_string()))?;
            let report = verify_key(&db_path, &parsed_key, &cipher_spec)
                .map_err(|e| MosuError::Crypto(e.to_string()))?;
            let out = json!({
                "db": db_path.display().to_string(),
                "spec": cipher_spec.name(),
                "valid": report.valid,
                "mac_ok": report.mac_ok,
                "header_ok": report.header_ok,
                "error": report.error,
            });
            Ok(Some(render_value(&out, format)))
        }
        KeyCommands::ImportPassphrase {
            passphrase,
            db,
            verify,
            spec,
        } => {
            let parsed = parse_key(&passphrase).map_err(|e| MosuError::Crypto(e.to_string()))?;
            let mut verified = None;
            if verify {
                let db_path = db
                    .clone()
                    .or_else(|| cfg.db_path.clone().map(PathBuf::from))
                    .ok_or_else(|| {
                        MosuError::InvalidArgument(
                            "--verify requires --db or configured db_path".to_string(),
                        )
                    })?;
                let cipher_spec =
                    spec_by_name(&spec).map_err(|e| MosuError::Crypto(e.to_string()))?;
                let rep = verify_key(&db_path, &parsed, &cipher_spec)
                    .map_err(|e| MosuError::Crypto(e.to_string()))?;
                if !rep.valid {
                    return Err(MosuError::Crypto(
                        rep.error
                            .unwrap_or_else(|| "key verification failed".to_string()),
                    ));
                }
                verified = Some(true);
            }
            if parsed.is_raw() {
                cfg.key_hex = Some(passphrase.trim().to_string());
            } else {
                cfg.passphrase = Some(passphrase);
            }
            if let Some(db_path) = db {
                cfg.db_path = Some(db_path.display().to_string());
            }
            cfg.save_to(config_path)?;
            let out = json!({
                "saved": true,
                "is_raw_key": parsed.is_raw(),
                "verified": verified,
                "config_path": config_path.display().to_string(),
            });
            Ok(Some(render_value(&out, format)))
        }
    }
}

fn resolve_qqnt_key(cli_key: Option<String>, config_key: Option<String>) -> Result<String> {
    cli_key
        .or(config_key)
        .or_else(|| std::env::var("MOSU_QQNT_KEY").ok())
        .map(|key| key.trim().to_string())
        .filter(|key| !key.is_empty())
        .ok_or_else(|| {
            MosuError::InvalidArgument(
                "missing 16-character QQ NT key: pass --key, set qqnt_key in config.json, or set MOSU_QQNT_KEY"
                    .to_string(),
            )
        })
}

fn handle_qq(action: QqCommands, config_path: &Path, format: OutputFormat) -> Result<Option<String>> {
    let cfg = MosuConfig::load_from(config_path)?;
    match action {
        QqCommands::Locate { root } => {
            let found = qq_locate(root.as_deref());
            let rows: Vec<Value> = found
                .into_iter()
                .map(|p| {
                    let size_bytes = fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
                    json!({
                        "path": p.display().to_string(),
                        "size_bytes": size_bytes,
                    })
                })
                .collect();
            Ok(Some(render_value(&Value::Array(rows), format)))
        }
        QqCommands::Info { db } => {
            let db_path = db
                .or_else(|| cfg.qqnt_db_path.clone().map(PathBuf::from))
                .ok_or_else(|| {
                    MosuError::InvalidArgument(
                        "missing --db path (and qqnt_db_path not set in config.json)".to_string(),
                    )
                })?;
            let meta = qq_info(&db_path)?;
            Ok(Some(render_serializable(&meta, format)?))
        }
        QqCommands::Verify { db, key } => {
            let db_path = db
                .or_else(|| cfg.qqnt_db_path.clone().map(PathBuf::from))
                .ok_or_else(|| {
                    MosuError::InvalidArgument(
                        "missing --db path (and qqnt_db_path not set in config.json)".to_string(),
                    )
                })?;
            let key_str = resolve_qqnt_key(key, cfg.qqnt_key)?;
            let rep = qq_verify(&db_path, &key_str)?;
            let out = json!({
                "db": db_path.display().to_string(),
                "valid": rep.valid,
                "mac_ok": rep.mac_ok,
                "header_ok": rep.header_ok,
                "error": rep.error,
            });
            Ok(Some(render_value(&out, format)))
        }
        QqCommands::Unlock {
            db,
            key,
            out,
            allow_mismatch,
        } => {
            let db_path = db
                .or_else(|| cfg.qqnt_db_path.clone().map(PathBuf::from))
                .ok_or_else(|| {
                    MosuError::InvalidArgument(
                        "missing --db path (and qqnt_db_path not set in config.json)".to_string(),
                    )
                })?;
            let key_str = resolve_qqnt_key(key, cfg.qqnt_key)?;
            let report = qq_unlock(&db_path, &key_str, &out, allow_mismatch)?;
            let val = json!({
                "src": db_path.display().to_string(),
                "out": out.display().to_string(),
                "spec": report.spec,
                "pages": report.pages,
                "mismatched": report.mismatched,
                "bytes": report.bytes,
                "wal_frames": report.wal_frames,
                "wal_warning": report.wal_warning,
            });
            Ok(Some(render_value(&val, format)))
        }
    }
}

fn handle_index(
    action: IndexCommands,
    config_path: &Path,
    index_override: Option<&Path>,
    format: OutputFormat,
) -> Result<Option<String>> {
    let cfg = MosuConfig::load_from(config_path)?;
    let idx = cfg.effective_index_path(index_override);
    match action {
        IndexCommands::Sync {
            source,
            wechat_dir,
            wechat_key,
            qqnt_db,
            qqnt_key,
            full,
        } => {
            let mut store = IndexStore::open(&idx)?;
            let mut results = Vec::new();
            let src_filter = source.into_source_kind();

            let want_wechat = src_filter.is_none() || src_filter == Some(SourceKind::WeChat);
            let want_qq = src_filter.is_none() || src_filter == Some(SourceKind::QqNt);

            if want_wechat
                && let Some(dir) = wechat_dir.or_else(|| cfg.db_path.clone().map(PathBuf::from))
            {
                let mut wc_cfg = WeChatConfig::new(dir);
                if let Some(k) = wechat_key.or_else(|| cfg.effective_wechat_key().map(String::from))
                {
                    wc_cfg = wc_cfg.with_db_key(k);
                }
                if let Some(img_k) = cfg.img_key_hex.clone() {
                    wc_cfg = wc_cfg.with_img_key_hex(img_k);
                }
                let ds = WeChatDataSource::open(wc_cfg)?;
                let stats = if full {
                    store.ingest_source_since(&ds, None)?
                } else {
                    store.ingest_source(&ds)?
                };
                results.push(stats);
            }

            if want_qq
                && let Some(db) = qqnt_db.or_else(|| cfg.qqnt_db_path.clone().map(PathBuf::from))
            {
                let mut qq_cfg = QqNtConfig::new(db);
                if let Some(k) = qqnt_key
                    .or_else(|| cfg.qqnt_key.clone())
                    .or_else(|| std::env::var("MOSU_QQNT_KEY").ok())
                {
                    qq_cfg = qq_cfg.with_key(k);
                }
                let ds = QqNtDataSource::open(qq_cfg)?;
                let stats = if full {
                    store.ingest_source_since(&ds, None)?
                } else {
                    store.ingest_source(&ds)?
                };
                results.push(stats);
            }

            if results.is_empty() {
                return Err(MosuError::InvalidArgument(
                    "no data source configured to sync; pass --wechat-dir / --qqnt-db or run `mosu init`"
                        .to_string(),
                ));
            }
            Ok(Some(render_serializable(&results, format)?))
        }
        IndexCommands::Schema => {
            let sandbox = ReadOnlySqlSandbox::open(&idx)?;
            let schema = sandbox.describe_schema();
            if format == OutputFormat::Json {
                Ok(Some(render_serializable(schema, format)?))
            } else {
                let mut rows = Vec::new();
                for table in &schema.tables {
                    for col in &table.columns {
                        rows.push(json!({
                            "table": table.name,
                            "column": col.name,
                            "type": col.data_type,
                            "not_null": col.not_null,
                            "primary_key": col.primary_key,
                        }));
                    }
                }
                Ok(Some(render_value(&Value::Array(rows), format)))
            }
        }
    }
}

async fn handle_agent(
    action: AgentCommands,
    config_path: &Path,
    index_override: Option<&Path>,
    format: OutputFormat,
) -> Result<Option<String>> {
    let cfg = MosuConfig::load_from(config_path)?;
    match action {
        AgentCommands::Ask {
            question,
            base_url,
            api_key,
            model,
            write_model,
            max_steps,
            no_persist,
        } => {
            let idx = cfg.effective_index_path(index_override);
            let engine = build_agent_engine(
                &cfg,
                &idx,
                base_url.as_deref(),
                api_key.as_deref(),
                model.as_deref(),
                write_model.as_deref(),
            )?;
            let opts = AskOptions {
                max_steps,
                persist: !no_persist,
                source: "cli".to_string(),
                ..AskOptions::default()
            };
            let record = engine.ask(&question, opts).await?;
            if format == OutputFormat::Json {
                Ok(Some(render_serializable(&record, format)?))
            } else {
                let summary = json!({
                    "run_id": record.id,
                    "status": format!("{:?}", record.status),
                    "answer": record.answer,
                    "steps": record.steps.len(),
                    "evidence": record.evidence.len(),
                    "contract_ok": record.contract.ok_to_proceed,
                });
                Ok(Some(render_value(&summary, format)))
            }
        }
        AgentCommands::Runs { id, limit } => {
            let store = RunStore::new(default_runs_dir());
            if let Some(run_id) = id {
                let record = store
                    .load(&run_id)?
                    .ok_or_else(|| MosuError::NotFound(format!("run not found: {run_id}")))?;
                Ok(Some(render_serializable(&record, format)?))
            } else {
                let runs = store.list(limit)?;
                Ok(Some(render_serializable(&runs, format)?))
            }
        }
    }
}

async fn handle_bot(
    action: BotCommands,
    config_path: &Path,
    format: OutputFormat,
) -> Result<Option<String>> {
    let cfg = MosuConfig::load_from(config_path)?;
    match action {
        BotCommands::Chat {
            message,
            persona,
            corpus,
            conv_id,
            base_url,
            api_key,
            model,
            max_retries,
        } => {
            let resolved_persona = if let Some(p) = Persona::builtin(&persona) {
                p
            } else {
                Persona::from_json_file(&persona)?
            };
            let samples = if let Some(corpus_path) = corpus {
                load_corpus(&corpus_path)?
            } else {
                Vec::new()
            };
            let (url, key, mdl) =
                cfg.resolve_llm(base_url.as_deref(), api_key.as_deref(), model.as_deref())?;
            let llm = Arc::new(OpenAiCompatClient::new(url, key, mdl)?);
            let retriever = StyleRetriever::new(samples);
            let checker = StyleChecker::from_persona(&resolved_persona);
            let service =
                BotService::new(retriever, resolved_persona, checker, llm).with_max_retries(max_retries);
            let reply = service.chat(&message, &conv_id).await?;
            Ok(Some(render_serializable(&reply, format)?))
        }
        BotCommands::Personas { file } => {
            let mut personas = Persona::builtin_all();
            if let Some(path) = file {
                personas.extend(load_personas_from_json_file(&path)?);
            }
            if format == OutputFormat::Json {
                Ok(Some(render_serializable(&personas, format)?))
            } else {
                let rows: Vec<Value> = personas
                    .into_iter()
                    .map(|p| {
                        json!({
                            "id": p.id,
                            "name": p.name,
                            "max_chars": p.max_chars,
                            "max_exclamations": p.max_exclamations,
                            "rules": p.style_rules.len(),
                        })
                    })
                    .collect();
                Ok(Some(render_value(&Value::Array(rows), format)))
            }
        }
    }
}

async fn handle_wechat(
    action: WeChatCommands,
    config_path: &Path,
    format: OutputFormat,
) -> Result<Option<String>> {
    match action {
        WeChatCommands::Agent { action } => {
            crate::agent_wechat::handle(action, config_path, format).await
        }
        WeChatCommands::Status { state_dir, max_age } => {
            let dir = state_dir.unwrap_or_else(default_wechat_bot_dir);
            let ilink_cfg = ILinkConfig::new("", &dir);
            let hb_path = ilink_cfg.heartbeat_path();
            let sync_path = ilink_cfg.sync_path();
            let ctx_path = ilink_cfg.context_path();
            let alive = is_alive(&hb_path, max_age);
            let cursor_state = load_cursor_state(&sync_path, &ctx_path).unwrap_or_default();
            let heartbeat: Option<Value> = fs::read_to_string(&hb_path)
                .ok()
                .and_then(|s| serde_json::from_str(&s).ok());
            let payload = json!({
                "state_dir": dir.display().to_string(),
                "alive": alive,
                "max_age_secs": max_age,
                "heartbeat_path": hb_path.display().to_string(),
                "heartbeat": heartbeat,
                "cursor": cursor_state.cursor,
                "tracked_users": cursor_state.context_tokens.len(),
            });
            Ok(Some(render_value(&payload, format)))
        }
    }
}

async fn handle_dispatch(
    action: DispatchCommands,
    config_path: &Path,
    index_override: Option<&Path>,
    format: OutputFormat,
) -> Result<Option<String>> {
    let cfg = MosuConfig::load_from(config_path)?;
    match action {
        DispatchCommands::Serve {
            port,
            token,
            base_url,
            api_key,
            model,
            write_model,
            journal_path,
        } => {
            let idx = cfg.effective_index_path(index_override);
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let engine = Arc::new(build_agent_engine(
                &cfg,
                &idx,
                base_url.as_deref(),
                api_key.as_deref(),
                model.as_deref(),
                write_model.as_deref(),
            )?);
            let journal = match journal_path {
                Some(p) => Arc::new(DispatchJournal::with_persistence(500, &p)?),
                None => Arc::new(DispatchJournal::new(500)),
            };
            let executor = Arc::new(AgentEngineExecutor::new(engine));
            let coord = DispatchCoordinator::new(executor, journal);
            let server = DispatchServer::start(port, bearer, coord).await?;
            eprintln!("mosu dispatch server listening on {}", server.base_url());
            tokio::signal::ctrl_c().await?;
            server.shutdown().await;
            Ok(None)
        }
        DispatchCommands::Send {
            question,
            port,
            token,
        } => {
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let resp = dispatch_post(
                port,
                "/dispatch/send",
                &bearer,
                Some(json!({ "question": question })),
            )
            .await?;
            Ok(Some(render_value(&resp, format)))
        }
        DispatchCommands::Queue {
            question,
            port,
            token,
        } => {
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let resp = dispatch_post(
                port,
                "/dispatch/queue",
                &bearer,
                Some(json!({ "question": question })),
            )
            .await?;
            Ok(Some(render_value(&resp, format)))
        }
        DispatchCommands::Steer {
            instruction,
            port,
            token,
        } => {
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let resp = dispatch_post(
                port,
                "/dispatch/steer",
                &bearer,
                Some(json!({ "instruction": instruction })),
            )
            .await?;
            Ok(Some(render_value(&resp, format)))
        }
        DispatchCommands::Stop { port, token } => {
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let resp = dispatch_post(port, "/dispatch/stop", &bearer, None).await?;
            Ok(Some(render_value(&resp, format)))
        }
        DispatchCommands::Tail { limit, port, token } => {
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let url = format!("http://127.0.0.1:{port}/dispatch/tail?limit={limit}");
            let client = reqwest::Client::new();
            let resp = client
                .get(&url)
                .bearer_auth(&bearer)
                .send()
                .await
                .map_err(|e| MosuError::Other(format!("dispatch tail request failed: {e}")))?;
            let body: Value = resp
                .json()
                .await
                .map_err(|e| MosuError::Parse(format!("invalid dispatch tail JSON: {e}")))?;
            Ok(Some(render_value(&body, format)))
        }
        DispatchCommands::Stream {
            since,
            follow,
            run_id,
            port,
            token,
        } => {
            let bearer = cfg.resolve_dispatch_token(token.as_deref())?;
            let follow_flag = if follow { 1 } else { 0 };
            let mut url = format!(
                "http://127.0.0.1:{port}/dispatch/stream?since={since}&follow={follow_flag}"
            );
            if let Some(rid) = run_id {
                url.push_str(&format!("&run_id={rid}"));
            }
            let client = reqwest::Client::new();
            let mut resp = client
                .get(&url)
                .bearer_auth(&bearer)
                .send()
                .await
                .map_err(|e| MosuError::Other(format!("dispatch stream request failed: {e}")))?;
            if !resp.status().is_success() {
                let status = resp.status();
                let text = resp.text().await.unwrap_or_default();
                return Err(MosuError::Other(format!(
                    "dispatch stream returned HTTP {status}: {text}"
                )));
            }
            let mut buf = String::new();
            while let Some(chunk) = resp
                .chunk()
                .await
                .map_err(|e| MosuError::Other(format!("dispatch stream read failed: {e}")))?
            {
                buf.push_str(&String::from_utf8_lossy(&chunk));
                while let Some(pos) = buf.find('\n') {
                    let line = buf[..pos].trim().to_string();
                    buf.drain(..=pos);
                    if !line.is_empty() {
                        println!("{line}");
                    }
                }
            }
            let tail = buf.trim();
            if !tail.is_empty() {
                println!("{tail}");
            }
            Ok(None)
        }
    }
}

async fn dispatch_post(
    port: u16,
    path: &str,
    bearer: &str,
    payload: Option<Value>,
) -> Result<Value> {
    let url = format!("http://127.0.0.1:{port}{path}");
    let client = reqwest::Client::new();
    let mut req = client.post(&url).bearer_auth(bearer);
    if let Some(body) = payload {
        req = req.json(&body);
    }
    let resp = req
        .send()
        .await
        .map_err(|e| MosuError::Other(format!("dispatch POST {path} failed: {e}")))?;
    let body: Value = resp
        .json()
        .await
        .map_err(|e| MosuError::Parse(format!("invalid dispatch JSON response: {e}")))?;
    Ok(body)
}

fn build_agent_engine(
    cfg: &MosuConfig,
    index_path: &Path,
    base_url: Option<&str>,
    api_key: Option<&str>,
    model: Option<&str>,
    write_model: Option<&str>,
) -> Result<AgentEngine> {
    let toolbox = Arc::new(AgentToolBox::open(index_path)?);
    let (url, key, mdl) = cfg.resolve_llm(base_url, api_key, model)?;
    let collect_llm = Arc::new(OpenAiAgentLlm::new(&url, &key, &mdl));
    let mut engine =
        AgentEngine::new(toolbox, collect_llm).with_run_store(RunStore::new(default_runs_dir()));

    let resolved_write_model = write_model
        .map(String::from)
        .or_else(|| cfg.llm.as_ref().and_then(|l| l.write_model.clone()));
    if let Some(w_model) = resolved_write_model.filter(|s| !s.trim().is_empty()) {
        let w_url = cfg
            .llm
            .as_ref()
            .and_then(|l| l.write_base_url.clone())
            .unwrap_or_else(|| url.clone());
        let w_key = cfg
            .llm
            .as_ref()
            .and_then(|l| l.write_api_key.clone())
            .unwrap_or_else(|| key.clone());
        engine = engine.with_write_llm(Arc::new(OpenAiAgentLlm::new(w_url, w_key, w_model)));
    }

    Ok(engine)
}

impl SourceFilterArg {
    #[must_use]
    pub fn into_source_kind(self) -> Option<SourceKind> {
        match self {
            Self::All => None,
            Self::Wechat => Some(SourceKind::WeChat),
            Self::Qqnt => Some(SourceKind::QqNt),
        }
    }
}
