//! WeChat iLink bot channel & local `127.0.0.1` dispatch server.
//!
//! - [`ilink`]: Official WeChat iLink bot channel connecting to `mosu-bot::BotService`
//!   with cursor persistence, `context_token` mapping, and heartbeat liveness detection.
//! - [`journal`]: Globally monotonic `seq` runtime event journal with `since` replay
//!   and automatic secret redaction (`sk-`, `Bearer `, `api_key`, etc.).
//! - [`dispatch`]: `Idle`/`Running` dispatch coordinator (`send`/`queue`/`steer`/`stop`/`tail`/`subscribe`),
//!   constant-time token verification (`verify_token_ct`), and a loopback-only `127.0.0.1`
//!   HTTP/1.1 + NDJSON server.

pub mod agent_wechat;
pub mod dispatch;
pub mod ilink;
pub mod journal;
pub mod onebot;

pub const CRATE_NAME: &str = "mosu-channels";

pub use dispatch::{
    AgentEngineExecutor, CoordinatorState, CoordinatorStatus, DispatchAccepted,
    DispatchCoordinator, DispatchError, DispatchExecutor, DispatchRunContext, DispatchRunOutcome,
    DispatchServer, MAX_REQUEST_BODY_BYTES, SteerAccepted, SteerChannel, StopAccepted, TailEntry,
    TailResult, verify_token_ct,
};
pub use ilink::{
    BOT_AGENT, CHANNEL_VERSION, DEFAULT_ILINK_BASE_URL, DEFAULT_ILINK_CDN_BASE_URL,
    DEFAULT_LONG_POLL_TIMEOUT_SECS, HeartbeatPayload, HttpILinkTransport, ILINK_APP_ID,
    ILinkChannel, ILinkConfig, ILinkCursorState, ILinkInboundMessage, ILinkTransport, ILinkUpdates,
    PollReport, SentReplyRecord, encode_client_version, extract_text_from_raw, is_alive,
    load_cursor_state, save_cursor_state, write_heartbeat,
};
pub use journal::{
    DEFAULT_MAX_EVENTS, DispatchEvent, DispatchEventKind, DispatchJournal, DispatchSubscription,
    REDACTED, redact_secrets,
};
pub use onebot::{OneBotClient, OneBotConfig, OneBotMedia, OneBotTarget};

#[cfg(test)]
mod tests {
    use std::collections::VecDeque;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::Duration;

    use async_trait::async_trait;
    use chrono::Utc;
    use mosu_agent::RunStatus;
    use mosu_bot::{
        BotService, ChatMessage, LlmClient, Persona, StyleChecker, StyleRetriever,
        load_corpus_from_str,
    };
    use mosu_model::Result;
    use serde_json::{Value, json};
    use tokio::sync::Notify;

    use super::*;

    static TEST_DIR_SEQ: AtomicU64 = AtomicU64::new(1);

    struct TempDirGuard(PathBuf);

    impl TempDirGuard {
        fn new(tag: &str) -> Self {
            let seq = TEST_DIR_SEQ.fetch_add(1, Ordering::Relaxed);
            let pid = std::process::id();
            let dir = std::env::temp_dir().join(format!("mosu_channels_test_{tag}_{pid}_{seq}"));
            std::fs::create_dir_all(&dir).expect("create temp test dir");
            Self(dir)
        }
    }

    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    // -----------------------------------------------------------------------
    // 1. iLink Channel Mock & Tests
    // -----------------------------------------------------------------------

    struct MockBotLlm {
        reply: String,
    }

    #[async_trait]
    impl LlmClient for MockBotLlm {
        async fn chat(&self, _messages: &[ChatMessage]) -> Result<String> {
            Ok(self.reply.clone())
        }
    }

    struct MockILinkTransport {
        updates_queue: Mutex<VecDeque<ILinkUpdates>>,
        requested_cursors: Mutex<Vec<String>>,
        sent_messages: Mutex<Vec<(String, String, String)>>,
    }

    impl MockILinkTransport {
        fn new(batches: Vec<ILinkUpdates>) -> Self {
            Self {
                updates_queue: Mutex::new(batches.into()),
                requested_cursors: Mutex::new(Vec::new()),
                sent_messages: Mutex::new(Vec::new()),
            }
        }
    }

    #[async_trait]
    impl ILinkTransport for MockILinkTransport {
        async fn get_updates(&self, cursor: &str) -> Result<ILinkUpdates> {
            self.requested_cursors
                .lock()
                .expect("lock")
                .push(cursor.to_string());
            let next = self
                .updates_queue
                .lock()
                .expect("lock")
                .pop_front()
                .unwrap_or_else(|| ILinkUpdates {
                    messages: Vec::new(),
                    next_cursor: cursor.to_string(),
                });
            Ok(next)
        }

        async fn send_text(&self, to_user_id: &str, context_token: &str, text: &str) -> Result<()> {
            self.sent_messages.lock().expect("lock").push((
                to_user_id.to_string(),
                context_token.to_string(),
                text.to_string(),
            ));
            Ok(())
        }
    }

    fn make_test_bot(reply_text: &str) -> BotService {
        let samples = load_corpus_from_str(
            r#"{"text":"今天加班到十点先歇会儿吧","session":"wechat","kind":"text"}"#,
        );
        let retriever = StyleRetriever::new(samples);
        let persona = Persona::default_listener();
        let checker = StyleChecker::from_persona(&persona);
        let llm = Arc::new(MockBotLlm {
            reply: reply_text.to_string(),
        });
        BotService::new(retriever, persona, checker, llm)
    }

    #[tokio::test]
    async fn ilink_poll_once_replies_and_persists_cursor_ctx_and_heartbeat() {
        let dir = TempDirGuard::new("ilink");
        let config = ILinkConfig::new("test_bot_token", &dir.0);

        let transport = Arc::new(MockILinkTransport::new(vec![
            ILinkUpdates {
                messages: vec![ILinkInboundMessage {
                    from_user_id: "wx_user_001".to_string(),
                    context_token: Some("ctx_abc_123".to_string()),
                    text: "今天加班到十点好累".to_string(),
                }],
                next_cursor: "cursor_v2".to_string(),
            },
            // Second poll omits context_token to verify persisted fallback mapping.
            ILinkUpdates {
                messages: vec![ILinkInboundMessage {
                    from_user_id: "wx_user_001".to_string(),
                    context_token: None,
                    text: "刚到家".to_string(),
                }],
                next_cursor: "cursor_v3".to_string(),
            },
        ]));

        let bot = make_test_bot("辛苦了，先喝口水歇会儿");
        let mut channel = ILinkChannel::new(config.clone(), transport.clone()).expect("init");

        let report1 = channel.poll_once(&bot).await.expect("poll_once 1");
        assert_eq!(report1.fetched, 1);
        assert_eq!(report1.replied, 1);
        assert_eq!(report1.next_cursor, "cursor_v2");
        assert_eq!(report1.replies[0].to_user_id, "wx_user_001");
        assert_eq!(report1.replies[0].context_token, "ctx_abc_123");
        assert_eq!(report1.replies[0].reply_text, "辛苦了，先喝口水歇会儿");

        // Heartbeat should be fresh and alive.
        assert!(is_alive(&config.heartbeat_path(), 30));

        // Recreate channel from disk to verify cursor + context_token persistence across restarts.
        let mut reloaded = ILinkChannel::new(config.clone(), transport.clone()).expect("reload");
        assert_eq!(reloaded.cursor(), "cursor_v2");
        assert_eq!(
            reloaded
                .context_tokens()
                .get("wx_user_001")
                .map(String::as_str),
            Some("ctx_abc_123")
        );

        let report2 = reloaded.poll_once(&bot).await.expect("poll_once 2");
        assert_eq!(report2.replied, 1);
        assert_eq!(report2.next_cursor, "cursor_v3");
        assert_eq!(report2.replies[0].context_token, "ctx_abc_123");

        let cursors = transport.requested_cursors.lock().expect("lock").clone();
        assert_eq!(cursors, vec!["", "cursor_v2"]);

        let sent = transport.sent_messages.lock().expect("lock").clone();
        assert_eq!(sent.len(), 2);
        assert_eq!(sent[0].1, "ctx_abc_123");
        assert_eq!(sent[1].1, "ctx_abc_123");

        // Stale heartbeat test.
        let stale = HeartbeatPayload {
            ts: Utc::now().timestamp() - 120,
            pid: std::process::id(),
            phase: "ok".to_string(),
            fails: 0,
            got: Some(0),
            err: None,
        };
        write_heartbeat(&config.heartbeat_path(), &stale).expect("write stale heartbeat");
        assert!(!is_alive(&config.heartbeat_path(), 60));
    }

    #[test]
    fn ilink_extract_text_and_version_encoding() {
        assert_eq!(encode_client_version("1.2.3"), (1 << 16) | (2 << 8) | 3);

        let text_msg = json!({
            "item_list": [{ "type": 1, "text_item": { "text": "你好呀" } }]
        });
        assert_eq!(extract_text_from_raw(&text_msg), "你好呀");

        let voice_msg = json!({
            "item_list": [{ "type": 3, "voice_item": { "text": "语音转写内容" } }]
        });
        assert_eq!(extract_text_from_raw(&voice_msg), "语音转写内容");

        let img_msg = json!({
            "item_list": [{ "type": 2 }]
        });
        assert_eq!(extract_text_from_raw(&img_msg), "[图片]");
    }

    #[tokio::test]
    async fn ilink_media_upload_encrypts_cdn_and_sends_image_item() {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        use tokio::net::{TcpListener, TcpStream};

        async fn read_http(socket: &mut TcpStream) -> String {
            let mut bytes = Vec::new();
            let mut buffer = [0u8; 4096];
            loop {
                let read = socket.read(&mut buffer).await.unwrap();
                if read == 0 {
                    break;
                }
                bytes.extend_from_slice(&buffer[..read]);
                if let Some(end) = bytes.windows(4).position(|window| window == b"\r\n\r\n") {
                    let header_end = end + 4;
                    let headers =
                        String::from_utf8_lossy(&bytes[..header_end]).to_ascii_lowercase();
                    let length = headers
                        .lines()
                        .find_map(|line| line.strip_prefix("content-length:"))
                        .and_then(|value| value.trim().parse::<usize>().ok())
                        .unwrap_or(0);
                    if bytes.len() >= header_end + length {
                        break;
                    }
                }
            }
            String::from_utf8_lossy(&bytes).into_owned()
        }

        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let mut requests = Vec::new();
            for _ in 0..3 {
                let (mut socket, _) = listener.accept().await.unwrap();
                let request = read_http(&mut socket).await;
                let path = request.lines().next().unwrap_or_default();
                if path.contains("/ilink/bot/getuploadurl") {
                    let body = r#"{"upload_param":"upload-param"}"#;
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    socket.write_all(response.as_bytes()).await.unwrap();
                } else if path.contains("/c2c/upload") {
                    let response = "HTTP/1.1 200 OK\r\nx-encrypted-param: encrypted-param\r\nContent-Length: 0\r\nConnection: close\r\n\r\n";
                    socket.write_all(response.as_bytes()).await.unwrap();
                } else {
                    let body = "{}";
                    let response = format!(
                        "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{}",
                        body.len(),
                        body
                    );
                    socket.write_all(response.as_bytes()).await.unwrap();
                }
                requests.push(request);
            }
            requests
        });
        let config = ILinkConfig::new("token", std::env::temp_dir().join("mosu-ilink-media-test"))
            .with_base_url(format!("http://{address}"));
        let transport = HttpILinkTransport::from_config(&config)
            .unwrap()
            .with_cdn_base_url(format!("http://{address}/c2c"));
        transport
            .send_image(
                "wxid_user",
                "ctx-token",
                "tiny.png",
                &[0x89, b'P', b'N', b'G', 0, 1, 2, 3],
            )
            .await
            .unwrap();
        let requests = server.await.unwrap();
        assert!(requests[0].contains("getuploadurl"));
        assert!(requests[1].contains("encrypted_query_param=upload-param"));
        assert!(requests[2].contains("\"type\":2"));
        assert!(requests[2].contains("encrypted-param"));
    }

    // -----------------------------------------------------------------------
    // 2. Constant-Time Auth, Secret Redaction & Journal Replay Tests
    // -----------------------------------------------------------------------

    #[test]
    fn verify_token_constant_time_semantics() {
        assert!(verify_token_ct("secret-token-1234", "secret-token-1234"));
        assert!(!verify_token_ct("secret-token-1234", "secret-token-1235"));
        assert!(!verify_token_ct("secret-token-1234", "short"));
        assert!(!verify_token_ct("", ""));
        assert!(!verify_token_ct("abc", ""));
    }

    #[test]
    fn journal_redacts_secrets_and_replays_since_cursor() {
        let dir = TempDirGuard::new("journal");
        let log_path = dir.0.join("dispatch.ndjson");
        let journal = DispatchJournal::with_persistence(10, &log_path).expect("journal");

        // Test standalone redact_secrets helper.
        let scrubbed = redact_secrets(
            "header Authorization: Bearer eyJhbGciOiJIUzI1NiJ9.payload key=sk-proj-1234567890abcdef api_key=my_secret_999",
            &[],
        );
        assert!(!scrubbed.contains("eyJhbGciOiJIUzI1NiJ9"));
        assert!(!scrubbed.contains("sk-proj-1234567890abcdef"));
        assert!(!scrubbed.contains("my_secret_999"));
        assert!(scrubbed.contains("[REDACTED]"));

        // Event 1: includes structured sensitive field + inline sk- and Bearer token.
        let ev1 = journal.append(
            DispatchEventKind::ToolStarted,
            "run_1",
            "calling api with Bearer tok_live_987654321 and sk-ant-abcdef123456",
            Some(json!({
                "api_key": "super_secret_xyz",
                "note": "safe text"
            })),
        );
        assert_eq!(ev1.seq, 1);
        assert!(!ev1.text.contains("tok_live_987654321"));
        assert!(!ev1.text.contains("sk-ant-abcdef123456"));
        assert_eq!(
            ev1.data
                .as_ref()
                .and_then(|v| v.get("api_key"))
                .and_then(Value::as_str),
            Some(REDACTED)
        );

        // Event 2: repeats the previously captured secret in a plain text field — must still be redacted.
        let ev2 = journal.append(
            DispatchEventKind::Status,
            "run_1",
            "echoing super_secret_xyz in plain text",
            None,
        );
        assert_eq!(ev2.seq, 2);
        assert!(!ev2.text.contains("super_secret_xyz"));
        assert!(ev2.text.contains(REDACTED));

        let ev3 = journal.append(DispatchEventKind::RunCompleted, "run_1", "done", None);
        assert_eq!(ev3.seq, 3);

        // Replay since seq=1 should return only seq 2 and 3.
        let replayed = journal.logs_since(1, None);
        assert_eq!(replayed.len(), 2);
        assert_eq!(replayed[0].seq, 2);
        assert_eq!(replayed[1].seq, 3);

        // Persisted NDJSON file must never contain raw secrets and must restore seq on reload.
        let disk_raw = std::fs::read_to_string(&log_path).expect("read ndjson");
        assert!(!disk_raw.contains("super_secret_xyz"));
        assert!(!disk_raw.contains("tok_live_987654321"));
        assert!(!disk_raw.contains("sk-ant-abcdef123456"));

        let reloaded = DispatchJournal::with_persistence(10, &log_path).expect("reload");
        assert_eq!(reloaded.last_seq(), 3);
        assert_eq!(reloaded.logs_since(2, None).len(), 1);
    }

    #[tokio::test]
    async fn journal_subscribe_replays_then_streams_live_without_gaps() {
        let journal = Arc::new(DispatchJournal::new(50));
        journal.append(DispatchEventKind::RunStarted, "r1", "start", None);
        journal.append(DispatchEventKind::Status, "r1", "step 1", None);

        let mut sub = journal.subscribe(1, None);
        journal.append(DispatchEventKind::RunCompleted, "r1", "finish", None);

        let first = tokio::time::timeout(Duration::from_secs(1), sub.next())
            .await
            .expect("timeout")
            .expect("event");
        let second = tokio::time::timeout(Duration::from_secs(1), sub.next())
            .await
            .expect("timeout")
            .expect("event");

        assert_eq!(first.seq, 2);
        assert_eq!(second.seq, 3);
    }

    // -----------------------------------------------------------------------
    // 3. DispatchCoordinator State Machine Tests (send/queue/steer/stop/tail)
    // -----------------------------------------------------------------------

    /// Controllable mock executor that pauses on a `Notify` gate so tests can deterministically
    /// exercise busy rejection, queueing, mid-flight steer injection, and cooperative cancellation.
    struct GateExecutor {
        started: Arc<Notify>,
        release: Arc<Notify>,
    }

    impl GateExecutor {
        fn new() -> (Self, Arc<Notify>, Arc<Notify>) {
            let started = Arc::new(Notify::new());
            let release = Arc::new(Notify::new());
            (
                Self {
                    started: Arc::clone(&started),
                    release: Arc::clone(&release),
                },
                started,
                release,
            )
        }
    }

    #[async_trait]
    impl DispatchExecutor for GateExecutor {
        async fn execute(&self, ctx: DispatchRunContext) -> Result<DispatchRunOutcome> {
            self.started.notify_one();

            loop {
                if ctx.cancellation.is_cancelled() {
                    return Ok(DispatchRunOutcome {
                        answer: "stopped cooperatively".to_string(),
                        status: RunStatus::Cancelled,
                    });
                }

                tokio::select! {
                    _ = self.release.notified() => {
                        let steers = ctx.steer.snapshot();
                        let answer = if steers.is_empty() {
                            format!("done: {}", ctx.question)
                        } else {
                            format!("done: {} | steers={}", ctx.question, steers.join(";"))
                        };
                        return Ok(DispatchRunOutcome {
                            answer,
                            status: RunStatus::Completed,
                        });
                    }
                    _ = tokio::time::sleep(Duration::from_millis(15)) => {}
                }
            }
        }
    }

    #[tokio::test]
    async fn dispatch_send_busy_queue_steer_and_tail() {
        let (exec, started, release) = GateExecutor::new();
        let journal = Arc::new(DispatchJournal::new(100));
        let coord = DispatchCoordinator::new(Arc::new(exec), journal);

        // 1. Start first task via send.
        let r1 = coord.send("分析本月聊天").expect("send 1");
        assert_eq!(r1.status, "running");
        started.notified().await;

        // 2. Second send while busy must be explicitly rejected with BUSY.
        let busy_err = coord.send("插队任务").expect_err("must reject when busy");
        assert_eq!(busy_err.code, "BUSY");

        // 3. Queue a second task while first is running.
        let r2 = coord.queue("分析上月聊天").expect("queue 2");
        assert_eq!(r2.status, "queued");
        assert_eq!(r2.queue_position, Some(1));

        // 4. Steer the currently running first task.
        let steered = coord.steer("重点看凌晨时段").expect("steer");
        assert_eq!(steered.run_id, r1.run_id);
        assert_eq!(steered.steer_count, 1);

        // 5. Release first task; verify steer was received and second queued task auto-starts.
        release.notify_one();
        let done1 = coord
            .wait_for_run(&r1.run_id, Duration::from_secs(2))
            .await
            .expect("r1 finished");
        assert_eq!(done1.status, RunStatus::Completed);
        assert!(done1.answer.contains("重点看凌晨时段"));
        assert_eq!(done1.steers, vec!["重点看凌晨时段"]);

        // Wait for queued r2 to start, then release it.
        started.notified().await;
        release.notify_one();
        let done2 = coord
            .wait_for_run(&r2.run_id, Duration::from_secs(2))
            .await
            .expect("r2 finished");
        assert_eq!(done2.status, RunStatus::Completed);
        assert_eq!(done2.answer, "done: 分析上月聊天");

        // 6. Verify tail returns recent conclusions and last_assistant.
        let tail = coord.tail(5);
        assert_eq!(tail.entries.len(), 2);
        assert_eq!(tail.last_assistant.as_deref(), Some("done: 分析上月聊天"));
    }

    #[tokio::test]
    async fn dispatch_stop_cooperatively_cancels_active_run() {
        let (exec, started, _release) = GateExecutor::new();
        let journal = Arc::new(DispatchJournal::new(100));
        let coord = DispatchCoordinator::new(Arc::new(exec), journal);

        // Stop when idle returns NOT_CANCELLABLE.
        let idle_err = coord.stop().expect_err("stop when idle");
        assert_eq!(idle_err.code, "NOT_CANCELLABLE");

        let r1 = coord.send("长耗时分析").expect("send");
        started.notified().await;

        let stop = coord.stop().expect("stop running");
        assert_eq!(stop.run_id, r1.run_id);
        assert!(stop.cancelling);

        let finished = coord
            .wait_for_run(&r1.run_id, Duration::from_secs(2))
            .await
            .expect("cancelled run finished");
        assert_eq!(finished.status, RunStatus::Cancelled);
        assert_eq!(coord.status().state, CoordinatorState::Idle);
    }

    // -----------------------------------------------------------------------
    // 4. Local 127.0.0.1:0 HTTP Dispatch Server E2E Test
    // -----------------------------------------------------------------------

    struct InstantExecutor;

    #[async_trait]
    impl DispatchExecutor for InstantExecutor {
        async fn execute(&self, ctx: DispatchRunContext) -> Result<DispatchRunOutcome> {
            ctx.journal.append(
                DispatchEventKind::ToolFinished,
                &ctx.run_id,
                "secret leak attempt sk-test-1234567890abcd",
                None,
            );
            Ok(DispatchRunOutcome {
                answer: format!("ok: {}", ctx.question),
                status: RunStatus::Completed,
            })
        }
    }

    #[tokio::test]
    async fn http_dispatch_server_loopback_auth_and_ndjson_stream_e2e() {
        let journal = Arc::new(DispatchJournal::new(100));
        let coord = DispatchCoordinator::new(Arc::new(InstantExecutor), journal);
        let token = "local_dispatch_secret_token_64chars";

        let server = DispatchServer::start(0, token, coord.clone())
            .await
            .expect("start loopback server");
        assert!(server.local_addr().ip().is_loopback());
        let base = server.base_url();

        let client = reqwest::Client::new();

        // 1. /health returns 200 OK without auth.
        let health = client
            .get(format!("{base}/health"))
            .send()
            .await
            .expect("health req");
        assert_eq!(health.status(), 200);
        let health_json: Value = health.json().await.expect("health json");
        assert_eq!(health_json["ok"], true);

        // 2. Unauthorized request without token -> 401.
        let no_auth = client
            .post(format!("{base}/dispatch/send"))
            .json(&json!({ "question": "hello" }))
            .send()
            .await
            .expect("unauth req");
        assert_eq!(no_auth.status(), 401);

        // 3. Unauthorized request with wrong token -> 401.
        let bad_auth = client
            .get(format!("{base}/dispatch/tail"))
            .bearer_auth("wrong_token")
            .send()
            .await
            .expect("bad auth req");
        assert_eq!(bad_auth.status(), 401);

        // 4. Authorized POST /dispatch/send -> 200 OK.
        let send_resp = client
            .post(format!("{base}/dispatch/send"))
            .bearer_auth(token)
            .json(&json!({ "question": "统计群聊活跃度" }))
            .send()
            .await
            .expect("send req");
        assert_eq!(send_resp.status(), 200);
        let send_json: Value = send_resp.json().await.expect("send json");
        assert_eq!(send_json["ok"], true);
        let run_id = send_json["result"]["run_id"]
            .as_str()
            .expect("run_id")
            .to_string();

        coord
            .wait_for_run(&run_id, Duration::from_secs(2))
            .await
            .expect("wait run");

        // 5. Authorized GET /dispatch/tail -> 200 OK with latest answer.
        let tail_resp = client
            .get(format!("{base}/dispatch/tail?limit=5"))
            .bearer_auth(token)
            .send()
            .await
            .expect("tail req");
        assert_eq!(tail_resp.status(), 200);
        let tail_json: Value = tail_resp.json().await.expect("tail json");
        assert_eq!(
            tail_json["result"]["last_assistant"].as_str(),
            Some("ok: 统计群聊活跃度")
        );

        // 6. Authorized GET /dispatch/stream?since=1&follow=0 -> 200 NDJSON with redacted secrets.
        let stream_resp = client
            .get(format!("{base}/dispatch/stream?since=1&follow=0"))
            .bearer_auth(token)
            .send()
            .await
            .expect("stream req");
        assert_eq!(stream_resp.status(), 200);
        let content_type = stream_resp
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        assert!(content_type.contains("application/x-ndjson"));

        let ndjson_body = stream_resp.text().await.expect("stream text");
        assert!(!ndjson_body.contains("sk-test-1234567890abcd"));
        let lines: Vec<DispatchEvent> = ndjson_body
            .lines()
            .filter(|l| !l.trim().is_empty())
            .map(|l| serde_json::from_str::<DispatchEvent>(l).expect("valid ndjson event"))
            .collect();
        assert!(!lines.is_empty());
        assert!(lines.iter().all(|e| e.seq > 1));

        server.shutdown().await;
    }
}
