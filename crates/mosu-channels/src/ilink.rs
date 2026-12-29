//! WeChat official iLink Bot channel (`mosu-channels::ilink`).
//!
//! Connects to `mosu-bot::BotService` without ever touching raw chat databases:
//! - Long-polls `ilink/bot/getupdates` via [`ILinkTransport`] (async, mockable)
//! - Persists `cursor` (`wechat_sync.json`) and `context_token` mapping (`wechat_ctx.json`)
//! - Writes structured heartbeat files (`wechat.heartbeat`) and exposes [`is_alive`]
//! - Executes one poll-and-reply round via [`ILinkChannel::poll_once`]

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use aes::Aes128;
use async_trait::async_trait;
use base64::Engine;
use chrono::Utc;
use ecb::cipher::{BlockEncryptMut, KeyInit, block_padding::Pkcs7};
use md5::{Digest as _, Md5};
use mosu_bot::BotService;
use mosu_model::{MosuError, Result};
use reqwest::Client;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// Official iLink API base URL.
pub const DEFAULT_ILINK_BASE_URL: &str = "https://ilinkai.weixin.qq.com";
/// Public iLink app identifier from official plugin metadata.
pub const ILINK_APP_ID: &str = "bot";
/// Channel version reported in `base_info` and `iLink-App-ClientVersion`.
pub const CHANNEL_VERSION: &str = "1.0.0";
/// Agent identifier reported in `base_info`.
pub const BOT_AGENT: &str = "Mosu/2.0";

/// Official iLink protocol enum constants.
pub const MSG_TYPE_BOT: u32 = 2;
pub const MSG_STATE_FINISH: u32 = 2;
pub const ITEM_TEXT: u32 = 1;
pub const ITEM_IMAGE: u32 = 2;
pub const ITEM_VOICE: u32 = 3;
pub const ITEM_FILE: u32 = 4;
pub const ITEM_VIDEO: u32 = 5;

/// Default long-poll hold timeout in seconds (server holds ~35s).
pub const DEFAULT_LONG_POLL_TIMEOUT_SECS: u64 = 35;
/// WeChat CDN used by the iLink media upload flow.
pub const DEFAULT_ILINK_CDN_BASE_URL: &str = "https://novac2c.cdn.weixin.qq.com/c2c";

static UIN_NONCE: AtomicU64 = AtomicU64::new(1);

/// Configuration for the WeChat iLink bot channel.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ILinkConfig {
    /// iLink API base URL (default: [`DEFAULT_ILINK_BASE_URL`]).
    pub base_url: String,
    /// Bot bearer token obtained from QR login.
    pub token: String,
    /// Directory storing `wechat_sync.json`, `wechat_ctx.json`, and `wechat.heartbeat`.
    pub state_dir: PathBuf,
    /// Long-poll HTTP timeout in seconds (default: `35`).
    pub long_poll_timeout_secs: u64,
    /// Conversation bucket identifier passed to [`BotService::chat`] (default: `"wechat"`).
    pub conv_id: String,
}

impl ILinkConfig {
    /// Creates a new configuration with default iLink base URL and timeouts.
    #[must_use]
    pub fn new(token: impl Into<String>, state_dir: impl Into<PathBuf>) -> Self {
        Self {
            base_url: DEFAULT_ILINK_BASE_URL.to_string(),
            token: token.into(),
            state_dir: state_dir.into(),
            long_poll_timeout_secs: DEFAULT_LONG_POLL_TIMEOUT_SECS,
            conv_id: "wechat".to_string(),
        }
    }

    /// Overrides the iLink API base URL.
    #[must_use]
    pub fn with_base_url(mut self, base_url: impl Into<String>) -> Self {
        self.base_url = base_url.into().trim_end_matches('/').to_string();
        self
    }

    /// Overrides the long-poll timeout in seconds.
    #[must_use]
    pub fn with_long_poll_timeout_secs(mut self, secs: u64) -> Self {
        self.long_poll_timeout_secs = secs.max(1);
        self
    }

    /// Overrides the conversation bucket ID passed to [`BotService::chat`].
    #[must_use]
    pub fn with_conv_id(mut self, conv_id: impl Into<String>) -> Self {
        self.conv_id = conv_id.into();
        self
    }

    /// Path to persisted sync cursor file (`wechat_sync.json`).
    #[must_use]
    pub fn sync_path(&self) -> PathBuf {
        self.state_dir.join("wechat_sync.json")
    }

    /// Path to persisted `from_user_id -> context_token` map (`wechat_ctx.json`).
    #[must_use]
    pub fn context_path(&self) -> PathBuf {
        self.state_dir.join("wechat_ctx.json")
    }

    /// Path to liveness heartbeat file (`wechat.heartbeat`).
    #[must_use]
    pub fn heartbeat_path(&self) -> PathBuf {
        self.state_dir.join("wechat.heartbeat")
    }
}

/// A parsed inbound WeChat iLink message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ILinkInboundMessage {
    pub from_user_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub context_token: Option<String>,
    pub text: String,
}

/// Response batch from one `getupdates` long-poll call.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ILinkUpdates {
    pub messages: Vec<ILinkInboundMessage>,
    pub next_cursor: String,
}

/// Persisted cursor + per-user `context_token` map.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct ILinkCursorState {
    pub cursor: String,
    pub context_tokens: HashMap<String, String>,
}

/// Heartbeat file payload written on every poll phase.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct HeartbeatPayload {
    pub ts: i64,
    pub pid: u32,
    pub phase: String,
    pub fails: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub got: Option<usize>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub err: Option<String>,
}

impl HeartbeatPayload {
    #[must_use]
    pub fn now(phase: impl Into<String>, fails: u32) -> Self {
        Self {
            ts: Utc::now().timestamp(),
            pid: std::process::id(),
            phase: phase.into(),
            fails,
            got: None,
            err: None,
        }
    }

    #[must_use]
    pub fn with_got(mut self, got: usize) -> Self {
        self.got = Some(got);
        self
    }

    #[must_use]
    pub fn with_err(mut self, err: impl Into<String>) -> Self {
        self.err = Some(err.into());
        self
    }
}

/// Single reply record returned inside [`PollReport`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SentReplyRecord {
    pub to_user_id: String,
    pub context_token: String,
    pub inbound_text: String,
    pub reply_text: String,
}

/// Summary of one [`ILinkChannel::poll_once`] execution.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct PollReport {
    pub fetched: usize,
    pub replied: usize,
    pub next_cursor: String,
    pub replies: Vec<SentReplyRecord>,
}

/// Async, mockable transport abstraction for the WeChat iLink protocol.
#[async_trait]
pub trait ILinkTransport: Send + Sync {
    /// Long-polls for new inbound messages starting from `cursor`.
    async fn get_updates(&self, cursor: &str) -> Result<ILinkUpdates>;

    /// Sends a plain-text reply back to `to_user_id` bound to `context_token`.
    async fn send_text(&self, to_user_id: &str, context_token: &str, text: &str) -> Result<()>;

    /// Optional typing indicator (`status`: `1` = typing, `2` = cancel).
    async fn send_typing(&self, _to_user_id: &str, _context_token: &str) -> Result<()> {
        Ok(())
    }
}

/// Production HTTP implementation of [`ILinkTransport`] using `reqwest`.
#[derive(Debug, Clone)]
pub struct HttpILinkTransport {
    client: Client,
    base_url: String,
    token: String,
    long_poll_timeout: Duration,
    cdn_base_url: String,
}

impl HttpILinkTransport {
    /// Creates an HTTP iLink transport from [`ILinkConfig`].
    pub fn from_config(config: &ILinkConfig) -> Result<Self> {
        let client = Client::builder()
            .user_agent("Mozilla/5.0")
            .build()
            .map_err(|e| MosuError::Other(format!("failed to build reqwest client: {e}")))?;
        Ok(Self {
            client,
            base_url: config.base_url.trim_end_matches('/').to_string(),
            token: config.token.clone(),
            long_poll_timeout: Duration::from_secs(config.long_poll_timeout_secs),
            cdn_base_url: DEFAULT_ILINK_CDN_BASE_URL.to_string(),
        })
    }

    /// Overrides the CDN base URL (used by deterministic protocol tests).
    #[must_use]
    pub fn with_cdn_base_url(mut self, cdn_base_url: impl Into<String>) -> Self {
        self.cdn_base_url = cdn_base_url.into().trim_end_matches('/').to_string();
        self
    }

    fn base_info() -> Value {
        json!({
            "channel_version": CHANNEL_VERSION,
            "bot_agent": BOT_AGENT,
        })
    }

    fn apply_headers(&self, builder: reqwest::RequestBuilder) -> reqwest::RequestBuilder {
        let mut req = builder
            .header("Content-Type", "application/json")
            .header("AuthorizationType", "ilink_bot_token")
            .header("X-WECHAT-UIN", generate_wechat_uin())
            .header("iLink-App-Id", ILINK_APP_ID)
            .header(
                "iLink-App-ClientVersion",
                encode_client_version(CHANNEL_VERSION).to_string(),
            );
        if !self.token.is_empty() {
            req = req.header("Authorization", format!("Bearer {}", self.token));
        }
        req
    }

    /// Uploads and sends an image through the official iLink CDN flow.
    pub async fn send_image(
        &self,
        to_user_id: &str,
        context_token: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<()> {
        self.send_media(to_user_id, context_token, file_name, bytes, 1)
            .await
    }

    /// Uploads and sends a file through the official iLink CDN flow.
    pub async fn send_file(
        &self,
        to_user_id: &str,
        context_token: &str,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<()> {
        self.send_media(to_user_id, context_token, file_name, bytes, 3)
            .await
    }

    async fn send_media(
        &self,
        to_user_id: &str,
        context_token: &str,
        file_name: &str,
        plain: &[u8],
        media_type: u32,
    ) -> Result<()> {
        if plain.is_empty() {
            return Err(MosuError::InvalidArgument(
                "empty media payload".to_string(),
            ));
        }
        let filekey = uuid::Uuid::new_v4().simple().to_string();
        let aes_key = uuid::Uuid::new_v4().into_bytes();
        let aes_key_hex = hex_encode(&aes_key);
        let ciphertext = encrypt_aes_ecb_pkcs7(plain, &aes_key)?;
        let raw_md5 = format!("{:x}", Md5::digest(plain));
        let upload_body = json!({
            "filekey": filekey,
            "media_type": media_type,
            "to_user_id": to_user_id,
            "rawsize": plain.len(),
            "rawfilemd5": raw_md5,
            "filesize": ciphertext.len(),
            "no_need_thumb": true,
            "aeskey": aes_key_hex,
            "base_info": Self::base_info(),
        });
        let upload_url = format!("{}/ilink/bot/getuploadurl", self.base_url);
        let response = self
            .apply_headers(self.client.post(&upload_url))
            .timeout(Duration::from_secs(20))
            .json(&upload_body)
            .send()
            .await
            .map_err(|e| MosuError::Other(format!("iLink getuploadurl failed: {e}")))?;
        let status = response.status();
        let raw = response
            .text()
            .await
            .map_err(|e| MosuError::Other(format!("iLink getuploadurl read failed: {e}")))?;
        if !status.is_success() {
            return Err(MosuError::Other(format!(
                "iLink getuploadurl HTTP {status}: {}",
                raw.chars().take(300).collect::<String>()
            )));
        }
        let parsed: Value = serde_json::from_str(&raw)?;
        let upload_param = parsed
            .get("upload_param")
            .and_then(Value::as_str)
            .filter(|value| !value.is_empty())
            .ok_or_else(|| {
                MosuError::Parse("iLink getuploadurl missing upload_param".to_string())
            })?;

        let cdn_url = format!(
            "{}/upload?encrypted_query_param={}&filekey={filekey}",
            self.cdn_base_url,
            urlencoding_encode(upload_param)
        );
        let response = self
            .client
            .post(cdn_url)
            .header("Content-Type", "application/octet-stream")
            .timeout(Duration::from_secs(60))
            .body(ciphertext)
            .send()
            .await
            .map_err(|e| MosuError::Other(format!("iLink CDN upload failed: {e}")))?;
        let status = response.status();
        let encrypted_param = response
            .headers()
            .get("x-encrypted-param")
            .and_then(|value| value.to_str().ok())
            .map(ToOwned::to_owned);
        if !status.is_success() {
            return Err(MosuError::Other(format!("iLink CDN upload HTTP {status}")));
        }
        let encrypted_param = encrypted_param.ok_or_else(|| {
            MosuError::Parse("iLink CDN response missing x-encrypted-param".to_string())
        })?;

        let aes_key_b64 = base64::engine::general_purpose::STANDARD.encode(aes_key_hex.as_bytes());
        let media = json!({
            "encrypt_query_param": encrypted_param,
            "aes_key": aes_key_b64,
            "encrypt_type": 1,
        });
        let item = if media_type == 1 {
            json!({
                "type": ITEM_IMAGE,
                "image_item": { "media": media }
            })
        } else {
            json!({
                "type": ITEM_FILE,
                "file_item": {
                    "media": media,
                    "file_name": file_name,
                    "md5": format!("{:x}", Md5::digest(plain)),
                    "len": plain.len().to_string(),
                }
            })
        };
        let body = json!({
            "msg": {
                "to_user_id": to_user_id,
                "client_id": format!("mosu-{}", uuid::Uuid::new_v4().simple()),
                "message_type": MSG_TYPE_BOT,
                "message_state": MSG_STATE_FINISH,
                "context_token": context_token,
                "item_list": [item],
            },
            "base_info": Self::base_info(),
        });
        let url = format!("{}/ilink/bot/sendmessage", self.base_url);
        let response = self
            .apply_headers(self.client.post(&url))
            .timeout(Duration::from_secs(20))
            .json(&body)
            .send()
            .await
            .map_err(|e| MosuError::Other(format!("iLink media sendmessage failed: {e}")))?;
        let status = response.status();
        if !status.is_success() {
            let raw = response.text().await.unwrap_or_default();
            return Err(MosuError::Other(format!(
                "iLink media sendmessage HTTP {status}: {}",
                raw.chars().take(300).collect::<String>()
            )));
        }
        Ok(())
    }
}

fn encrypt_aes_ecb_pkcs7(plain: &[u8], key: &[u8; 16]) -> Result<Vec<u8>> {
    let cipher = ecb::Encryptor::<Aes128>::new_from_slice(key)
        .map_err(|_| MosuError::Crypto("invalid iLink AES key".to_string()))?;
    let mut buffer = plain.to_vec();
    buffer.resize(plain.len() + 16, 0);
    let encrypted_len = cipher
        .encrypt_padded_mut::<Pkcs7>(&mut buffer, plain.len())
        .map_err(|_| MosuError::Crypto("iLink media padding failed".to_string()))?
        .len();
    buffer.truncate(encrypted_len);
    Ok(buffer)
}

fn hex_encode(bytes: &[u8]) -> String {
    const HEX: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(bytes.len() * 2);
    for &byte in bytes {
        out.push(char::from(HEX[usize::from(byte >> 4)]));
        out.push(char::from(HEX[usize::from(byte & 0x0f)]));
    }
    out
}

fn urlencoding_encode(value: &str) -> String {
    value
        .bytes()
        .map(|byte| {
            if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_' | b'.' | b'~') {
                char::from(byte).to_string()
            } else {
                format!("%{byte:02X}")
            }
        })
        .collect()
}

#[async_trait]
impl ILinkTransport for HttpILinkTransport {
    async fn get_updates(&self, cursor: &str) -> Result<ILinkUpdates> {
        let url = format!("{}/ilink/bot/getupdates", self.base_url);
        let body = json!({
            "get_updates_buf": cursor,
            "base_info": Self::base_info(),
        });

        let response = match self
            .apply_headers(self.client.post(&url))
            .timeout(self.long_poll_timeout)
            .json(&body)
            .send()
            .await
        {
            Ok(resp) => resp,
            Err(err) if err.is_timeout() => {
                // Long-poll timeout is normal control flow, not a fatal error.
                return Ok(ILinkUpdates {
                    messages: Vec::new(),
                    next_cursor: cursor.to_string(),
                });
            }
            Err(err) => {
                return Err(MosuError::Other(format!(
                    "iLink getupdates network error: {err}"
                )));
            }
        };

        let status = response.status();
        let raw_text = response
            .text()
            .await
            .map_err(|e| MosuError::Other(format!("iLink getupdates read body failed: {e}")))?;
        if !status.is_success() {
            let preview: String = raw_text.chars().take(200).collect();
            return Err(MosuError::Other(format!(
                "iLink getupdates HTTP {status}: {preview}"
            )));
        }

        let parsed: Value = serde_json::from_str(&raw_text)?;
        let next_cursor = parsed
            .get("get_updates_buf")
            .and_then(Value::as_str)
            .filter(|s| !s.is_empty())
            .unwrap_or(cursor)
            .to_string();

        let mut messages = Vec::new();
        if let Some(arr) = parsed.get("msgs").and_then(Value::as_array) {
            for item in arr {
                let from_user_id = item
                    .get("from_user_id")
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string();
                let context_token = item
                    .get("context_token")
                    .and_then(Value::as_str)
                    .filter(|s| !s.is_empty())
                    .map(ToString::to_string);
                let text = extract_text_from_raw(item);
                if !from_user_id.is_empty() && !text.is_empty() {
                    messages.push(ILinkInboundMessage {
                        from_user_id,
                        context_token,
                        text,
                    });
                }
            }
        }

        Ok(ILinkUpdates {
            messages,
            next_cursor,
        })
    }

    async fn send_text(&self, to_user_id: &str, context_token: &str, text: &str) -> Result<()> {
        let url = format!("{}/ilink/bot/sendmessage", self.base_url);
        let body = json!({
            "msg": {
                "to_user_id": to_user_id,
                "message_type": MSG_TYPE_BOT,
                "message_state": MSG_STATE_FINISH,
                "context_token": context_token,
                "item_list": [
                    {
                        "type": ITEM_TEXT,
                        "text_item": { "text": text }
                    }
                ]
            },
            "base_info": Self::base_info(),
        });

        let response = self
            .apply_headers(self.client.post(&url))
            .timeout(Duration::from_secs(15))
            .json(&body)
            .send()
            .await
            .map_err(|e| MosuError::Other(format!("iLink sendmessage failed: {e}")))?;

        let status = response.status();
        if !status.is_success() {
            let raw = response.text().await.unwrap_or_default();
            let preview: String = raw.chars().take(200).collect();
            return Err(MosuError::Other(format!(
                "iLink sendmessage HTTP {status}: {preview}"
            )));
        }
        Ok(())
    }
}

/// High-level WeChat iLink channel orchestrating polling, persistence, heartbeat, and [`BotService`].
pub struct ILinkChannel {
    config: ILinkConfig,
    transport: Arc<dyn ILinkTransport>,
    state: ILinkCursorState,
    fails: u32,
}

impl ILinkChannel {
    /// Creates a new channel and loads any previously persisted cursor & `context_token` map.
    pub fn new(config: ILinkConfig, transport: Arc<dyn ILinkTransport>) -> Result<Self> {
        let state = load_cursor_state(&config.sync_path(), &config.context_path())?;
        Ok(Self {
            config,
            transport,
            state,
            fails: 0,
        })
    }

    /// Returns the active [`ILinkConfig`].
    #[must_use]
    pub fn config(&self) -> &ILinkConfig {
        &self.config
    }

    /// Returns the current cursor string.
    #[must_use]
    pub fn cursor(&self) -> &str {
        &self.state.cursor
    }

    /// Returns the persisted `from_user_id -> context_token` map.
    #[must_use]
    pub fn context_tokens(&self) -> &HashMap<String, String> {
        &self.state.context_tokens
    }

    /// Runs a single poll-and-reply round:
    /// 1. Writes a `"polling"` heartbeat.
    /// 2. Calls [`ILinkTransport::get_updates`] with the persisted cursor.
    /// 3. Persists the updated cursor and writes an `"ok"` heartbeat.
    /// 4. For each inbound message, resolves `context_token`, calls [`BotService::chat`],
    ///    sends the reply back via [`ILinkTransport::send_text`], and persists updated context tokens.
    pub async fn poll_once(&mut self, bot: &BotService) -> Result<PollReport> {
        write_heartbeat(
            &self.config.heartbeat_path(),
            &HeartbeatPayload::now("polling", self.fails),
        )?;

        let updates = match self.transport.get_updates(&self.state.cursor).await {
            Ok(updates) => {
                self.fails = 0;
                updates
            }
            Err(err) => {
                self.fails = self.fails.saturating_add(1);
                let _ = write_heartbeat(
                    &self.config.heartbeat_path(),
                    &HeartbeatPayload::now("retry", self.fails).with_err(err.to_string()),
                );
                return Err(err);
            }
        };

        if !updates.next_cursor.is_empty() {
            self.state.cursor = updates.next_cursor.clone();
        }
        save_cursor_state(
            &self.config.sync_path(),
            &self.config.context_path(),
            &self.state,
        )?;
        write_heartbeat(
            &self.config.heartbeat_path(),
            &HeartbeatPayload::now("ok", 0).with_got(updates.messages.len()),
        )?;

        let fetched = updates.messages.len();
        let mut replies = Vec::new();

        for msg in updates.messages {
            let from = msg.from_user_id.trim();
            let text = msg.text.trim();
            if from.is_empty() || text.is_empty() {
                continue;
            }

            let ctx_token = match msg.context_token.as_deref().filter(|s| !s.is_empty()) {
                Some(tok) => {
                    self.state
                        .context_tokens
                        .insert(from.to_string(), tok.to_string());
                    tok.to_string()
                }
                None => self
                    .state
                    .context_tokens
                    .get(from)
                    .cloned()
                    .unwrap_or_default(),
            };

            let _ = self.transport.send_typing(from, &ctx_token).await;

            let bot_reply = bot.chat(text, &self.config.conv_id).await?;
            self.transport
                .send_text(from, &ctx_token, &bot_reply.reply)
                .await?;

            replies.push(SentReplyRecord {
                to_user_id: from.to_string(),
                context_token: ctx_token,
                inbound_text: text.to_string(),
                reply_text: bot_reply.reply,
            });
        }

        save_cursor_state(
            &self.config.sync_path(),
            &self.config.context_path(),
            &self.state,
        )?;

        Ok(PollReport {
            fetched,
            replied: replies.len(),
            next_cursor: self.state.cursor.clone(),
            replies,
        })
    }
}

/// Extracts displayable text from a raw iLink message JSON object.
///
/// Prefers text items or voice transcripts; falls back to media placeholders (`[图片]` etc.).
#[must_use]
pub fn extract_text_from_raw(msg: &Value) -> String {
    let Some(items) = msg.get("item_list").and_then(Value::as_array) else {
        return String::new();
    };

    for item in items {
        let item_type = item.get("type").and_then(Value::as_u64).unwrap_or(0) as u32;
        if item_type == ITEM_TEXT
            && let Some(txt) = item
                .get("text_item")
                .and_then(|v| v.get("text"))
                .and_then(Value::as_str)
            && !txt.is_empty()
        {
            return txt.to_string();
        }
        if item_type == ITEM_VOICE
            && let Some(txt) = item
                .get("voice_item")
                .and_then(|v| v.get("text"))
                .and_then(Value::as_str)
            && !txt.is_empty()
        {
            return txt.to_string();
        }
    }

    for item in items {
        let item_type = item.get("type").and_then(Value::as_u64).unwrap_or(0) as u32;
        match item_type {
            ITEM_IMAGE => return "[图片]".to_string(),
            ITEM_VIDEO => return "[视频]".to_string(),
            ITEM_FILE => return "[文件]".to_string(),
            ITEM_VOICE => return "[语音]".to_string(),
            _ => {}
        }
    }

    String::new()
}

/// Loads persisted `cursor` (`wechat_sync.json`) and `context_token` map (`wechat_ctx.json`).
pub fn load_cursor_state(sync_path: &Path, context_path: &Path) -> Result<ILinkCursorState> {
    let mut state = ILinkCursorState::default();

    if sync_path.exists() {
        let raw = std::fs::read_to_string(sync_path)?;
        if let Ok(val) = serde_json::from_str::<Value>(&raw)
            && let Some(buf) = val.get("buf").and_then(Value::as_str)
        {
            state.cursor = buf.to_string();
        }
    }

    if context_path.exists() {
        let raw = std::fs::read_to_string(context_path)?;
        if let Ok(map) = serde_json::from_str::<HashMap<String, String>>(&raw) {
            state.context_tokens = map;
        }
    }

    Ok(state)
}

/// Persists `cursor` and `context_token` map to disk.
pub fn save_cursor_state(
    sync_path: &Path,
    context_path: &Path,
    state: &ILinkCursorState,
) -> Result<()> {
    write_json_file(sync_path, &json!({ "buf": state.cursor }))?;
    write_json_file(context_path, &state.context_tokens)?;
    Ok(())
}

/// Writes a [`HeartbeatPayload`] JSON file for external liveness checks.
pub fn write_heartbeat(heartbeat_path: &Path, payload: &HeartbeatPayload) -> Result<()> {
    write_json_file(heartbeat_path, payload)
}

/// Checks whether a heartbeat file exists, parses cleanly, and its `ts` is within `max_age_secs`.
#[must_use]
pub fn is_alive(heartbeat_path: &Path, max_age_secs: u64) -> bool {
    let Ok(raw) = std::fs::read_to_string(heartbeat_path) else {
        return false;
    };
    let Ok(payload) = serde_json::from_str::<HeartbeatPayload>(&raw) else {
        return false;
    };
    let now = Utc::now().timestamp();
    let age = now - payload.ts;
    age >= 0 && (age as u64) <= max_age_secs
}

/// Encodes `"major.minor.patch"` into `0x00MMNNPP` uint32 as required by iLink headers.
#[must_use]
pub fn encode_client_version(version: &str) -> u32 {
    let mut parts = [0u32; 3];
    for (idx, seg) in version.split('.').take(3).enumerate() {
        parts[idx] = seg.parse::<u32>().unwrap_or(0) & 0xFF;
    }
    (parts[0] << 16) | (parts[1] << 8) | parts[2]
}

fn generate_wechat_uin() -> String {
    let nanos = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0);
    let seq = UIN_NONCE.fetch_add(1, Ordering::Relaxed);
    let mixed = nanos.wrapping_mul(6364136223846793005).wrapping_add(seq);
    let uin = (mixed ^ (mixed >> 32)) as u32;
    base64_encode(uin.to_string().as_bytes())
}

fn base64_encode(input: &[u8]) -> String {
    const TABLE: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(input.len().div_ceil(3) * 4);
    for chunk in input.chunks(3) {
        let b0 = chunk[0] as u32;
        let b1 = if chunk.len() > 1 { chunk[1] as u32 } else { 0 };
        let b2 = if chunk.len() > 2 { chunk[2] as u32 } else { 0 };
        let triple = (b0 << 16) | (b1 << 8) | b2;

        out.push(TABLE[((triple >> 18) & 0x3F) as usize] as char);
        out.push(TABLE[((triple >> 12) & 0x3F) as usize] as char);
        if chunk.len() > 1 {
            out.push(TABLE[((triple >> 6) & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
        if chunk.len() > 2 {
            out.push(TABLE[(triple & 0x3F) as usize] as char);
        } else {
            out.push('=');
        }
    }
    out
}

fn write_json_file<T: Serialize + ?Sized>(path: &Path, value: &T) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let body = serde_json::to_string_pretty(value)?;
    std::fs::write(path, body)?;
    Ok(())
}
