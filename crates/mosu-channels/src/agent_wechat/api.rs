//! Agent WeChat v4.12 HTTP API. Do not propagate URLs, credentials or response
//! bodies to diagnostics. Only the send method can mutate a remote resource.
use std::time::Duration;

use reqwest::{Client, Method, RequestBuilder, StatusCode, Url};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

use super::{Config, Fault, Outcome};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Account {
    id: String,
    own_username: Option<String>,
    authenticated: bool,
    connection: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Page {
    pub items: Vec<Event>,
    pub next_cursor: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Event {
    pub account_id: Option<String>,
    pub cursor: String,
    pub kind: String,
    pub created_at: String,
    pub data: Value,
}

#[derive(Deserialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub(super) struct Message {
    pub id: String,
    pub account_id: String,
    pub thread_id: String,
    pub sender_id: Option<String>,
    pub direction: Option<String>,
    pub r#type: i64,
    pub body: Option<String>,
    pub created_at: Option<String>,
    pub recall: Option<Value>,
    pub mentions: Value,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Thread {
    account_id: String,
    id: String,
    kind: String,
    last_message: Option<Value>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Receipt {
    pub account_id: String,
    pub destination: String,
    pub state: String,
}

pub(super) struct Api {
    client: Client,
    base: Url,
    token: String,
}

impl Api {
    pub fn new(config: &Config, token: String) -> Outcome<Self> {
        let mut base = Url::parse(&format!("http://127.0.0.1:{}/v1/accounts", config.port))
            .map_err(|_| Fault::Configuration)?;
        base.path_segments_mut().unwrap().push(&config.account_id);
        let client = Client::builder()
            .no_proxy()
            .redirect(reqwest::redirect::Policy::none())
            .timeout(Duration::from_secs(8))
            .build()
            .map_err(|_| Fault::Unavailable)?;
        Ok(Self {
            client,
            base,
            token,
        })
    }

    fn request(&self, method: Method, parts: &[&str]) -> RequestBuilder {
        let mut url = self.base.clone();
        url.path_segments_mut().unwrap().extend(parts);
        self.client.request(method, url).bearer_auth(&self.token)
    }

    async fn read<T: DeserializeOwned>(&self, request: RequestBuilder) -> Outcome<T> {
        let mut response = request.send().await.map_err(|_| Fault::Unavailable)?;
        match response.status() {
            StatusCode::UNAUTHORIZED | StatusCode::FORBIDDEN => return Err(Fault::Token),
            StatusCode::NOT_FOUND => return Err(Fault::Missing),
            StatusCode::GONE => return Err(Fault::Expired),
            code if !code.is_success() => return Err(Fault::Unavailable),
            _ => {}
        }
        let mut buf = Vec::new();
        while let Some(chunk) = response.chunk().await.map_err(|_| Fault::Unavailable)? {
            if buf.len() + chunk.len() > 4 * 1024 * 1024 {
                return Err(Fault::Protocol);
            }
            buf.extend_from_slice(&chunk);
        }
        serde_json::from_slice(&buf).map_err(|_| Fault::Protocol)
    }

    pub async fn online(&self, config: &Config) -> Outcome<()> {
        let status: Account = self.read(self.request(Method::GET, &[])).await?;
        if !status.authenticated || status.connection != "online" {
            return Err(Fault::Offline);
        }
        if status.id != config.account_id
            || status.own_username.as_deref() != Some(&config.own_username)
        {
            return Err(Fault::Identity);
        }
        Ok(())
    }

    pub async fn events(&self, after: Option<&str>) -> Outcome<Page> {
        let query = match after {
            Some(cursor) => [("after", cursor), ("limit", "100")],
            None => [("newest", "true"), ("limit", "1")],
        };
        self.read(self.request(Method::GET, &["events"]).query(&query))
            .await
    }

    pub async fn message(&self, id: &str) -> Outcome<Message> {
        self.read(self.request(Method::GET, &["messages", id]))
            .await
    }

    pub async fn verify_thread(
        &self,
        account: &str,
        id: &str,
        group: bool,
    ) -> Outcome<Option<Value>> {
        let thread: Thread = self
            .read(self.request(Method::GET, &["threads", id]))
            .await?;
        let kind = if group { "group" } else { "direct" };
        if thread.account_id != account || thread.id != id || thread.kind != kind {
            return Err(Fault::Identity);
        }
        Ok(thread.last_message)
    }

    pub async fn current(&self, msg: &Message, group: bool) -> Outcome<bool> {
        let last = self
            .verify_thread(&msg.account_id, &msg.thread_id, group)
            .await?;
        Ok(last.is_some_and(|last| last["id"] == msg.id))
    }

    pub async fn send(&self, key: &str, thread: &str, text: &str) -> Outcome<Receipt> {
        self.read(
            self.request(Method::POST, &["sends"])
                .header("Idempotency-Key", key)
                .json(&json!({"threadId": thread, "text": text})),
        )
        .await
    }

    pub async fn lookup(&self, key: &str) -> Outcome<Receipt> {
        self.read(
            self.request(Method::GET, &["sends", "by-idempotency-key"])
                .query(&[("key", key)]),
        )
        .await
    }
}
