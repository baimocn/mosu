//! Runtime event journal for the local dispatch channel (`mosu-channels::journal`).
//!
//! Guarantees:
//! 1. Globally monotonic `seq` cursor (`1, 2, 3, ...`) for lossless `since` replay.
//! 2. Subscribe-before-replay ordering so reconnects never miss live events.
//! 3. Automatic secret redaction (`redact_secrets`) so `sk-`, `Bearer `, `api_key`,
//!    `token`, `secret`, `password`, and captured credentials are never persisted or broadcast.
//! 4. Bounded in-memory ring buffer (`VecDeque`) plus optional NDJSON file persistence.

use std::collections::{HashSet, VecDeque};
use std::fs::OpenOptions;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

use chrono::Utc;
use mosu_model::Result;
use regex::Regex;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value};
use tokio::sync::broadcast;

/// Default maximum number of events kept in the in-memory ring buffer.
pub const DEFAULT_MAX_EVENTS: usize = 500;

/// Replacement placeholder for redacted secrets.
pub const REDACTED: &str = "[REDACTED]";

/// Broadcast channel capacity for live subscribers.
const BROADCAST_CAPACITY: usize = 256;

/// Allowed event kinds emitted into [`DispatchJournal`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum DispatchEventKind {
    RunStarted,
    ToolStarted,
    ToolFinished,
    AssistantDelta,
    Status,
    Steer,
    RunCompleted,
    RunFailed,
    RunCancelled,
}

/// Single runtime event stored in [`DispatchJournal`] and streamed as NDJSON.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct DispatchEvent {
    pub seq: u64,
    pub ts_ms: i64,
    pub kind: DispatchEventKind,
    #[serde(rename = "runId")]
    pub run_id: String,
    pub text: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

/// Subscription handle combining historical replay (`seq > since`) with live broadcast events.
pub struct DispatchSubscription {
    replay: VecDeque<DispatchEvent>,
    live: broadcast::Receiver<DispatchEvent>,
    run_id_filter: Option<String>,
    last_emitted_seq: u64,
}

impl DispatchSubscription {
    /// Returns the next event (replaying buffered history first, then streaming live events).
    ///
    /// Returns `None` if the underlying journal was dropped.
    pub async fn next(&mut self) -> Option<DispatchEvent> {
        if let Some(ev) = self.replay.pop_front() {
            self.last_emitted_seq = self.last_emitted_seq.max(ev.seq);
            return Some(ev);
        }

        loop {
            match self.live.recv().await {
                Ok(ev) => {
                    if ev.seq <= self.last_emitted_seq {
                        continue;
                    }
                    if let Some(filter) = &self.run_id_filter
                        && !filter.is_empty()
                        && ev.run_id != *filter
                    {
                        continue;
                    }
                    self.last_emitted_seq = ev.seq;
                    return Some(ev);
                }
                Err(broadcast::error::RecvError::Lagged(_)) => continue,
                Err(broadcast::error::RecvError::Closed) => return None,
            }
        }
    }

    /// Drains only the buffered historical replay events (`seq > since`) without waiting for live events.
    pub fn drain_replay(&mut self) -> Vec<DispatchEvent> {
        let mut out = Vec::with_capacity(self.replay.len());
        while let Some(ev) = self.replay.pop_front() {
            self.last_emitted_seq = self.last_emitted_seq.max(ev.seq);
            out.push(ev);
        }
        out
    }
}

struct JournalInner {
    seq: u64,
    max_events: usize,
    events: VecDeque<DispatchEvent>,
    secrets: HashSet<String>,
    persist_path: Option<PathBuf>,
}

/// Thread-safe runtime event journal with monotonic `seq`, `since` replay, and secret redaction.
pub struct DispatchJournal {
    inner: Mutex<JournalInner>,
    tx: broadcast::Sender<DispatchEvent>,
}

impl DispatchJournal {
    /// Creates an in-memory bounded journal retaining up to `max_events` recent events.
    #[must_use]
    pub fn new(max_events: usize) -> Self {
        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Self {
            inner: Mutex::new(JournalInner {
                seq: 0,
                max_events: max_events.max(1),
                events: VecDeque::new(),
                secrets: HashSet::new(),
                persist_path: None,
            }),
            tx,
        }
    }

    /// Creates a journal backed by an append-only NDJSON file on disk.
    ///
    /// Existing lines in `path` are loaded to restore the monotonic `seq` and recent ring buffer.
    pub fn with_persistence(max_events: usize, path: impl Into<PathBuf>) -> Result<Self> {
        let path = path.into();
        let max_events = max_events.max(1);
        let mut events = VecDeque::new();
        let mut seq = 0u64;

        if path.exists() {
            let content = std::fs::read_to_string(&path)?;
            for line in content.lines() {
                let trimmed = line.trim();
                if trimmed.is_empty() {
                    continue;
                }
                if let Ok(ev) = serde_json::from_str::<DispatchEvent>(trimmed) {
                    seq = seq.max(ev.seq);
                    events.push_back(ev);
                    while events.len() > max_events {
                        events.pop_front();
                    }
                }
            }
        } else if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let (tx, _) = broadcast::channel(BROADCAST_CAPACITY);
        Ok(Self {
            inner: Mutex::new(JournalInner {
                seq,
                max_events,
                events,
                secrets: HashSet::new(),
                persist_path: Some(path),
            }),
            tx,
        })
    }

    /// Registers a known credential literal so any future event containing it is scrubbed.
    pub fn register_secret(&self, secret: impl Into<String>) {
        let secret = secret.into();
        if secret.is_empty() || secret == REDACTED {
            return;
        }
        let mut guard = self.inner.lock().expect("journal lock poisoned");
        guard.secrets.insert(secret);
    }

    /// Appends a sanitized event, persists it if configured, and broadcasts it to live subscribers.
    pub fn append(
        &self,
        kind: DispatchEventKind,
        run_id: impl Into<String>,
        text: impl Into<String>,
        data: Option<Value>,
    ) -> DispatchEvent {
        let run_id = run_id.into();
        let raw_text = text.into();

        {
            let mut guard = self.inner.lock().expect("journal lock poisoned");
            if let Some(val) = &data {
                collect_secrets_from_json(val, false, &mut guard.secrets);
            }

            let clean_data = data.map(|val| redact_json_value(&val, &mut guard.secrets));
            let clean_text = redact_secrets_with_capture(&raw_text, &mut guard.secrets);

            guard.seq += 1;
            let ev = DispatchEvent {
                seq: guard.seq,
                ts_ms: Utc::now().timestamp_millis(),
                kind,
                run_id,
                text: clean_text,
                data: clean_data,
            };

            guard.events.push_back(ev.clone());
            while guard.events.len() > guard.max_events {
                guard.events.pop_front();
            }

            if let Some(path) = &guard.persist_path {
                let _ = append_ndjson_line(path, &ev);
            }

            let _ = self.tx.send(ev.clone());
            ev
        }
    }

    /// Returns all retained events with `seq > since`, optionally filtered by `run_id`.
    #[must_use]
    pub fn logs_since(&self, since: u64, run_id: Option<&str>) -> Vec<DispatchEvent> {
        let guard = self.inner.lock().expect("journal lock poisoned");
        guard
            .events
            .iter()
            .filter(|ev| ev.seq > since)
            .filter(|ev| run_id.is_none_or(|id| id.is_empty() || ev.run_id == id))
            .cloned()
            .collect()
    }

    /// Returns the latest assigned monotonic `seq` (`0` if no events have been recorded yet).
    #[must_use]
    pub fn last_seq(&self) -> u64 {
        self.inner.lock().expect("journal lock poisoned").seq
    }

    /// Returns the number of distinct secret literals currently tracked for redaction.
    #[must_use]
    pub fn tracked_secret_count(&self) -> usize {
        self.inner
            .lock()
            .expect("journal lock poisoned")
            .secrets
            .len()
    }

    /// Subscribes to live events and replays any retained events with `seq > since`.
    ///
    /// Installs the live broadcast subscription **before** snapshotting history under the same
    /// mutex so no event can slip between replay and live delivery.
    #[must_use]
    pub fn subscribe(&self, since: u64, run_id: Option<String>) -> DispatchSubscription {
        let guard = self.inner.lock().expect("journal lock poisoned");
        let live = self.tx.subscribe();
        let replay: VecDeque<DispatchEvent> = guard
            .events
            .iter()
            .filter(|ev| ev.seq > since)
            .filter(|ev| {
                run_id
                    .as_deref()
                    .is_none_or(|id| id.is_empty() || ev.run_id == id)
            })
            .cloned()
            .collect();

        DispatchSubscription {
            replay,
            live,
            run_id_filter: run_id,
            last_emitted_seq: since,
        }
    }
}

impl Default for DispatchJournal {
    fn default() -> Self {
        Self::new(DEFAULT_MAX_EVENTS)
    }
}

/// Scrubs credentials (`sk-...`, `Bearer ...`, `api_key=...`, `token:...`, `ghp_...`, `AKIA...`)
/// and any caller-provided secret literals from `text`.
#[must_use]
pub fn redact_secrets(text: &str, known_secrets: &[String]) -> String {
    let mut set: HashSet<String> = known_secrets
        .iter()
        .filter(|s| !s.is_empty() && s.as_str() != REDACTED)
        .cloned()
        .collect();
    redact_secrets_with_capture(text, &mut set)
}

fn sensitive_key_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)key|token|secret|password|authorization")
            .expect("valid sensitive key regex")
    })
}

fn assign_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(
            r#"(?i)((?:[\w-]*(?:key|token|secret|password|authorization)[\w-]*)\s*["']?\s*(?:=|:|=>)\s*)("[^"\r\n]*"|'[^'\r\n]*'|[^\s,;}&]+)"#,
        )
        .expect("valid assign regex")
    })
}

fn bearer_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| {
        Regex::new(r"(?i)\bBearer\s+[A-Za-z0-9._~+/=-]{8,}").expect("valid bearer regex")
    })
}

fn literal_secret_res() -> &'static [Regex] {
    static RES: OnceLock<Vec<Regex>> = OnceLock::new();
    RES.get_or_init(|| {
        vec![
            Regex::new(r"\bsk-[A-Za-z0-9_-]{8,}\b").expect("valid sk regex"),
            Regex::new(r"\bgh[pousr]_[A-Za-z0-9]{16,}\b").expect("valid gh regex"),
            Regex::new(r"\bAKIA[A-Z0-9]{12,}\b").expect("valid akia regex"),
        ]
    })
}

fn redact_secrets_with_capture(text: &str, secrets: &mut HashSet<String>) -> String {
    if text.is_empty() {
        return String::new();
    }

    let mut captured: Vec<String> = Vec::new();

    // 1. HTTP `Bearer <token>` headers first so `Authorization: Bearer <tok>` does not
    //    mistakenly redact only the literal word `Bearer` and leave `<tok>` exposed.
    let step1 = bearer_re()
        .replace_all(text, |caps: &regex::Captures<'_>| {
            let whole = &caps[0];
            if let Some(tok) = whole.split_whitespace().nth(1)
                && !tok.is_empty()
                && tok != REDACTED
            {
                captured.push(tok.to_string());
            }
            format!("Bearer {REDACTED}")
        })
        .into_owned();

    // 2. Well-known API key prefixes (`sk-`, `ghp_`, `AKIA`).
    let mut step2 = step1;
    for rx in literal_secret_res() {
        step2 = rx
            .replace_all(&step2, |caps: &regex::Captures<'_>| {
                let whole = &caps[0];
                if !whole.is_empty() && whole != REDACTED {
                    captured.push(whole.to_string());
                }
                REDACTED.to_string()
            })
            .into_owned();
    }

    // 3. Key-value assignments like `api_key=xxx`, `"token": "xxx"`, `password: xxx`.
    let step3 = assign_re()
        .replace_all(&step2, |caps: &regex::Captures<'_>| {
            let prefix = &caps[1];
            let value = &caps[2];
            let (quote, raw) = strip_matching_quotes(value);
            if raw.eq_ignore_ascii_case("bearer") || raw == REDACTED {
                return format!("{prefix}{value}");
            }
            if !raw.is_empty() {
                captured.push(raw.to_string());
            }
            if let Some(q) = quote {
                format!("{prefix}{q}{REDACTED}{q}")
            } else {
                format!("{prefix}{REDACTED}")
            }
        })
        .into_owned();

    for s in captured {
        secrets.insert(s);
    }

    // 4. Replace all known secret literals (longest first to avoid partial substring collisions).
    let mut sorted: Vec<&String> = secrets
        .iter()
        .filter(|s| !s.is_empty() && s.as_str() != REDACTED)
        .collect();
    sorted.sort_by_key(|a| std::cmp::Reverse(a.len()));

    let mut out = step3;
    for secret in sorted {
        out = out.replace(secret.as_str(), REDACTED);
    }
    out
}

fn strip_matching_quotes(value: &str) -> (Option<char>, &str) {
    let bytes = value.as_bytes();
    if bytes.len() >= 2
        && (bytes[0] == b'"' || bytes[0] == b'\'')
        && bytes[0] == bytes[bytes.len() - 1]
    {
        return (Some(bytes[0] as char), &value[1..value.len() - 1]);
    }
    (None, value)
}

fn collect_secrets_from_json(value: &Value, sensitive: bool, secrets: &mut HashSet<String>) {
    match value {
        Value::String(s) => {
            if sensitive && !s.is_empty() && s != REDACTED {
                secrets.insert(s.clone());
            }
        }
        Value::Array(arr) => {
            for item in arr {
                collect_secrets_from_json(item, sensitive, secrets);
            }
        }
        Value::Object(map) => {
            for (k, v) in map {
                let child_sensitive = sensitive || sensitive_key_re().is_match(k);
                collect_secrets_from_json(v, child_sensitive, secrets);
            }
        }
        _ => {}
    }
}

fn redact_json_value(value: &Value, secrets: &mut HashSet<String>) -> Value {
    match value {
        Value::String(s) => Value::String(redact_secrets_with_capture(s, secrets)),
        Value::Array(arr) => Value::Array(
            arr.iter()
                .map(|item| redact_json_value(item, secrets))
                .collect(),
        ),
        Value::Object(map) => {
            let mut out = Map::with_capacity(map.len());
            for (k, v) in map {
                if sensitive_key_re().is_match(k) {
                    out.insert(k.clone(), Value::String(REDACTED.to_string()));
                } else {
                    out.insert(k.clone(), redact_json_value(v, secrets));
                }
            }
            Value::Object(out)
        }
        other => other.clone(),
    }
}

fn append_ndjson_line(path: &Path, event: &DispatchEvent) -> Result<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let mut file = OpenOptions::new().create(true).append(true).open(path)?;
    let line = serde_json::to_string(event)?;
    writeln!(file, "{line}")?;
    Ok(())
}
