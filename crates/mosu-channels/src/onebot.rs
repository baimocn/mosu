//! OneBot 11 WebSocket client used only as an explicit outbound action adapter.
//!
//! Mosu never starts, injects into, or controls a QQ/NapCat process. The user
//! supplies a WebSocket endpoint; this module connects as a normal client.

use std::time::Duration;

use base64::Engine;
use futures_util::{SinkExt, StreamExt};
use mosu_model::{MosuError, Result};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tokio::net::TcpStream;
use tokio::sync::Mutex;
use tokio_tungstenite::tungstenite::client::IntoClientRequest;
use tokio_tungstenite::tungstenite::protocol::Message as WsMessage;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Socket = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// OneBot WebSocket connection settings.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct OneBotConfig {
    pub ws_url: String,
    #[serde(default)]
    pub access_token: String,
    #[serde(default)]
    pub self_id: String,
}

impl OneBotConfig {
    #[must_use]
    pub fn new(ws_url: impl Into<String>) -> Self {
        Self {
            ws_url: ws_url.into(),
            access_token: String::new(),
            self_id: String::new(),
        }
    }

    #[must_use]
    pub fn with_access_token(mut self, token: impl Into<String>) -> Self {
        self.access_token = token.into();
        self
    }
}

/// Private chat or group target.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OneBotTarget {
    Private(i64),
    Group(i64),
}

/// One outbound media payload.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OneBotMedia {
    Image { file_name: String, bytes: Vec<u8> },
    File { file_name: String, bytes: Vec<u8> },
}

/// Serialized OneBot request/response client with echo correlation.
#[derive(Debug)]
pub struct OneBotClient {
    config: OneBotConfig,
    socket: Mutex<Option<Socket>>,
}

impl OneBotClient {
    pub fn new(config: OneBotConfig) -> Result<Self> {
        let url = config.ws_url.trim();
        if !(url.starts_with("ws://") || url.starts_with("wss://")) {
            return Err(MosuError::InvalidArgument(
                "OneBot WebSocket URL must start with ws:// or wss://".to_string(),
            ));
        }
        Ok(Self {
            config,
            socket: Mutex::new(None),
        })
    }

    #[must_use]
    pub const fn config(&self) -> &OneBotConfig {
        &self.config
    }

    /// Sends text to a private or group target.
    pub async fn send_text(&self, target: OneBotTarget, text: &str) -> Result<Value> {
        let action = action_for_target(target, false);
        self.call(
            action,
            json!({
                target_key(target): target_id(target),
                "message": [{ "type": "text", "data": { "text": text } }],
            }),
        )
        .await
    }

    /// Sends one text segment followed by an image or file segment.
    pub async fn send_media(
        &self,
        target: OneBotTarget,
        text: Option<&str>,
        media: OneBotMedia,
    ) -> Result<Value> {
        let (file_name, bytes, media_type) = match media {
            OneBotMedia::Image { file_name, bytes } => (file_name, bytes, "image"),
            OneBotMedia::File { file_name, bytes } => (file_name, bytes, "file"),
        };
        if bytes.is_empty() {
            return Err(MosuError::InvalidArgument(
                "empty media payload".to_string(),
            ));
        }
        if media_type == "file" {
            return self.upload_file(target, &file_name, &bytes).await;
        }
        let encoded = format!(
            "base64://{}",
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        );
        let mut message = Vec::new();
        if let Some(text) = text.filter(|text| !text.trim().is_empty()) {
            message.push(json!({ "type": "text", "data": { "text": text } }));
        }
        message.push(json!({
            "type": "image",
            "data": {
                "file": encoded,
                "summary": file_name,
            }
        }));
        self.call(
            action_for_target(target, false),
            json!({
                target_key(target): target_id(target),
                "message": message,
            }),
        )
        .await
    }

    /// Probes implementation capabilities before a file upload is offered.
    pub async fn capabilities(&self) -> Result<Value> {
        self.call("get_version_info", json!({})).await
    }

    async fn upload_file(
        &self,
        target: OneBotTarget,
        file_name: &str,
        bytes: &[u8],
    ) -> Result<Value> {
        let encoded = format!(
            "base64://{}",
            base64::engine::general_purpose::STANDARD.encode(bytes)
        );
        let (action, params) = match target {
            OneBotTarget::Private(user_id) => (
                "upload_private_file",
                json!({ "user_id": user_id, "file": encoded, "name": file_name }),
            ),
            OneBotTarget::Group(group_id) => (
                "upload_group_file",
                json!({ "group_id": group_id, "file": encoded, "name": file_name, "folder": "/" }),
            ),
        };
        self.call(action, params).await
    }

    async fn call(&self, action: &str, params: Value) -> Result<Value> {
        let echo = format!("mosu-{}", uuid::Uuid::new_v4().simple());
        let payload = json!({
            "action": action,
            "params": params,
            "echo": echo,
        });
        let mut guard = self.socket.lock().await;
        if guard.is_none() {
            *guard = Some(self.connect().await?);
        }
        let socket = guard.as_mut().expect("socket connected");
        socket
            .send(WsMessage::Text(payload.to_string().into()))
            .await
            .map_err(|e| MosuError::Other(format!("OneBot WebSocket send failed: {e}")))?;

        let read = async {
            loop {
                let message = socket
                    .next()
                    .await
                    .ok_or_else(|| MosuError::Other("OneBot WebSocket closed".to_string()))?
                    .map_err(|e| MosuError::Other(format!("OneBot WebSocket read failed: {e}")))?;
                let text = match message {
                    WsMessage::Text(text) => text.to_string(),
                    WsMessage::Binary(bytes) => String::from_utf8_lossy(&bytes).into_owned(),
                    WsMessage::Ping(bytes) => {
                        socket
                            .send(WsMessage::Pong(bytes))
                            .await
                            .map_err(|e| MosuError::Other(format!("OneBot pong failed: {e}")))?;
                        continue;
                    }
                    WsMessage::Close(_) => {
                        return Err(MosuError::Other("OneBot WebSocket closed".to_string()));
                    }
                    _ => continue,
                };
                let value: Value = serde_json::from_str(&text)
                    .map_err(|e| MosuError::Parse(format!("invalid OneBot JSON: {e}")))?;
                if value.get("echo").and_then(Value::as_str) == Some(echo.as_str()) {
                    if value.get("status").and_then(Value::as_str) == Some("failed") {
                        return Err(MosuError::Other(format!(
                            "OneBot action {action} failed: {}",
                            value.get("message").cloned().unwrap_or(Value::Null)
                        )));
                    }
                    return Ok(value.get("data").cloned().unwrap_or(value));
                }
            }
        };
        match tokio::time::timeout(Duration::from_secs(20), read).await {
            Ok(result) => {
                if result.is_err() {
                    *guard = None;
                }
                result
            }
            Err(_) => {
                *guard = None;
                Err(MosuError::Other(format!(
                    "OneBot action {action} timed out"
                )))
            }
        }
    }

    async fn connect(&self) -> Result<Socket> {
        let mut request = self
            .config
            .ws_url
            .as_str()
            .into_client_request()
            .map_err(|e| MosuError::InvalidArgument(format!("invalid OneBot WS request: {e}")))?;
        if !self.config.access_token.trim().is_empty() {
            request.headers_mut().insert(
                "Authorization",
                format!("Bearer {}", self.config.access_token.trim())
                    .parse()
                    .map_err(|_| MosuError::InvalidArgument("invalid OneBot token".to_string()))?,
            );
        }
        let (socket, _) = tokio_tungstenite::connect_async(request)
            .await
            .map_err(|e| MosuError::Other(format!("OneBot WebSocket connect failed: {e}")))?;
        Ok(socket)
    }
}

fn target_key(target: OneBotTarget) -> &'static str {
    match target {
        OneBotTarget::Private(_) => "user_id",
        OneBotTarget::Group(_) => "group_id",
    }
}

fn target_id(target: OneBotTarget) -> i64 {
    match target {
        OneBotTarget::Private(id) | OneBotTarget::Group(id) => id,
    }
}

fn action_for_target(target: OneBotTarget, upload: bool) -> &'static str {
    match (target, upload) {
        (OneBotTarget::Private(_), false) => "send_private_msg",
        (OneBotTarget::Group(_), false) => "send_group_msg",
        (OneBotTarget::Private(_), true) => "upload_private_file",
        (OneBotTarget::Group(_), true) => "upload_group_file",
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use futures_util::{SinkExt, StreamExt};
    use tokio::net::TcpListener;

    #[tokio::test]
    async fn websocket_echo_correlation_and_text_send() {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let mut socket = tokio_tungstenite::accept_async(stream).await.unwrap();
            let request: Value =
                serde_json::from_str(&socket.next().await.unwrap().unwrap().into_text().unwrap())
                    .unwrap();
            assert_eq!(request["action"], "send_private_msg");
            let echo = request["echo"].as_str().unwrap();
            socket
                .send(WsMessage::Text(
                    json!({"status":"ok","retcode":0,"data":{"message_id":42},"echo":echo})
                        .to_string()
                        .into(),
                ))
                .await
                .unwrap();
        });
        let client = OneBotClient::new(OneBotConfig::new(format!("ws://{address}"))).unwrap();
        let response = client
            .send_text(OneBotTarget::Private(12345), "hello")
            .await
            .unwrap();
        assert_eq!(response["message_id"], 42);
        server.await.unwrap();
    }
}
