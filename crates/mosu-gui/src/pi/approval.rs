//! In-conversation approval broker and artifact event emitter for the Pi host.
//! Every confirmation stays bounded by Rust host checks and cancels cleanly when
//! the owning turn stops, the conversation is deleted, or privacy lock activates.

use crate::state::AppRuntimeState;
use mosu_agent::CancellationHandle;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::Mutex,
    time::{Duration, SystemTime, UNIX_EPOCH},
};
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::oneshot;
use uuid::Uuid;

pub const APPROVAL_EVENT: &str = "mosu:pi-approval";
pub const ARTIFACT_EVENT: &str = "mosu:pi-artifact";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ApprovalKind {
    Grant,
    Write,
    Edit,
    Shell,
    Mcp,
    Personal,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ApprovalRequest {
    pub request_id: String,
    pub conversation_id: String,
    pub kind: ApprovalKind,
    pub title: String,
    pub summary: String,
    pub path: Option<String>,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub command: Option<String>,
    pub risk: String,
    pub created_at_ms: i64,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ApprovalEvent {
    Pending { request: ApprovalRequest },
    Resolved { request_id: String, conversation_id: String, approved: bool },
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct ArtifactEvent {
    pub id: String,
    pub conversation_id: String,
    pub path: String,
    pub title: String,
    pub kind: String,
    pub status: String,
    pub old_text: Option<String>,
    pub content: String,
    pub updated_at_ms: i64,
}

struct PendingApproval {
    conversation_id: String,
    tx: oneshot::Sender<bool>,
}

#[derive(Default)]
pub struct ApprovalBroker {
    pending: Mutex<HashMap<String, PendingApproval>>,
}

impl ApprovalBroker {
    #[must_use]
    pub fn new() -> Self {
        Self::default()
    }

    pub fn insert(&self, request_id: String, conversation_id: String, tx: oneshot::Sender<bool>) {
        let mut guard = self.pending.lock().expect("approval lock");
        guard.insert(request_id, PendingApproval { conversation_id, tx });
    }

    pub fn resolve(&self, request_id: &str, approved: bool) -> Option<String> {
        let mut guard = self.pending.lock().expect("approval lock");
        let entry = guard.remove(request_id)?;
        let conv = entry.conversation_id.clone();
        let _ = entry.tx.send(approved);
        Some(conv)
    }

    pub fn cancel_conversation(&self, conversation_id: &str) -> Vec<String> {
        let mut guard = self.pending.lock().expect("approval lock");
        let ids: Vec<String> = guard
            .iter()
            .filter(|(_, entry)| entry.conversation_id == conversation_id)
            .map(|(id, _)| id.clone())
            .collect();
        for id in &ids {
            if let Some(entry) = guard.remove(id) {
                let _ = entry.tx.send(false);
            }
        }
        ids
    }

    pub fn cancel_all(&self) -> Vec<(String, String)> {
        let mut guard = self.pending.lock().expect("approval lock");
        let entries: Vec<(String, PendingApproval)> = guard.drain().collect();
        entries
            .into_iter()
            .map(|(id, entry)| {
                let conv = entry.conversation_id.clone();
                let _ = entry.tx.send(false);
                (id, conv)
            })
            .collect()
    }

    pub fn remove_silent(&self, request_id: &str) {
        let mut guard = self.pending.lock().expect("approval lock");
        guard.remove(request_id);
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_millis() as i64)
}

#[derive(Clone, Debug)]
pub struct ApprovalDraft {
    pub kind: ApprovalKind,
    pub title: String,
    pub summary: String,
    pub path: Option<String>,
    pub old_text: Option<String>,
    pub new_text: Option<String>,
    pub command: Option<String>,
    pub risk: String,
}

impl ApprovalDraft {
    pub fn plain_text(&self) -> String {
        let mut parts = vec![self.title.clone(), self.summary.clone()];
        if let Some(path) = &self.path {
            parts.push(path.clone());
        }
        if let Some(cmd) = &self.command {
            parts.push(cmd.clone());
        }
        if let Some(old) = &self.old_text {
            parts.push(format!("原文\n{old}"));
        }
        if let Some(new) = &self.new_text {
            parts.push(format!("替换为\n{new}"));
        }
        parts.join("\n\n")
    }
}

pub async fn request_in_app(
    app: &AppHandle,
    conversation_id: &str,
    draft: ApprovalDraft,
    cancel: Option<&CancellationHandle>,
) -> Result<(), String> {
    if app.state::<AppRuntimeState>().is_media_blocked()
        || cancel.is_some_and(CancellationHandle::is_cancelled)
    {
        return Err("操作已停止".into());
    }
    let Some(broker) = app.try_state::<ApprovalBroker>() else {
        return super::confirm(app, draft.plain_text()).await;
    };
    let request_id = format!("apr_{}", Uuid::new_v4().simple());
    let req = ApprovalRequest {
        request_id: request_id.clone(),
        conversation_id: conversation_id.to_string(),
        kind: draft.kind,
        title: draft.title,
        summary: draft.summary,
        path: draft.path,
        old_text: draft.old_text,
        new_text: draft.new_text,
        command: draft.command,
        risk: draft.risk,
        created_at_ms: now_ms(),
    };
    let (tx, mut rx) = oneshot::channel();
    broker.insert(request_id.clone(), conversation_id.to_string(), tx);
    let _ = app.emit(APPROVAL_EVENT, &ApprovalEvent::Pending { request: req });

    let stop = async {
        loop {
            if app.state::<AppRuntimeState>().is_media_blocked()
                || cancel.is_some_and(CancellationHandle::is_cancelled)
            {
                break;
            }
            tokio::time::sleep(Duration::from_millis(80)).await;
        }
    };

    let approved = tokio::select! {
        biased;
        _ = stop => {
            broker.remove_silent(&request_id);
            let _ = app.emit(
                APPROVAL_EVENT,
                &ApprovalEvent::Resolved {
                    request_id: request_id.clone(),
                    conversation_id: conversation_id.to_string(),
                    approved: false,
                },
            );
            return Err("操作已停止".into());
        }
        res = &mut rx => res.unwrap_or(false),
    };

    let _ = app.emit(
        APPROVAL_EVENT,
        &ApprovalEvent::Resolved {
            request_id,
            conversation_id: conversation_id.to_string(),
            approved,
        },
    );

    if approved && !app.state::<AppRuntimeState>().is_media_blocked() {
        Ok(())
    } else {
        Err("本次授权已取消".into())
    }
}

pub fn emit_artifact(
    app: &AppHandle,
    conversation_id: &str,
    path: &str,
    kind: &str,
    old_text: Option<String>,
    content: String,
) {
    let title = std::path::Path::new(path)
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .filter(|n| !n.is_empty())
        .unwrap_or_else(|| path.to_string());
    let artifact = ArtifactEvent {
        id: format!("art_{}", Uuid::new_v4().simple()),
        conversation_id: conversation_id.to_string(),
        path: path.to_string(),
        title,
        kind: kind.to_string(),
        status: "saved".to_string(),
        old_text,
        content,
        updated_at_ms: now_ms(),
    };
    let _ = app.emit(ARTIFACT_EVENT, &artifact);
}

pub fn cancel_for_conversation(app: &AppHandle, conversation_id: &str) {
    if let Some(broker) = app.try_state::<ApprovalBroker>() {
        for request_id in broker.cancel_conversation(conversation_id) {
            let _ = app.emit(
                APPROVAL_EVENT,
                &ApprovalEvent::Resolved {
                    request_id,
                    conversation_id: conversation_id.to_string(),
                    approved: false,
                },
            );
        }
    }
}

pub fn cancel_all_for_lock(app: &AppHandle) {
    if let Some(broker) = app.try_state::<ApprovalBroker>() {
        for (request_id, conversation_id) in broker.cancel_all() {
            let _ = app.emit(
                APPROVAL_EVENT,
                &ApprovalEvent::Resolved {
                    request_id,
                    conversation_id,
                    approved: false,
                },
            );
        }
    }
}

#[tauri::command]
pub fn resolve_pi_approval(
    app: AppHandle,
    state: State<'_, AppRuntimeState>,
    broker: State<'_, ApprovalBroker>,
    request_id: String,
    approved: bool,
) -> Result<bool, String> {
    if approved && state.is_media_blocked() {
        if let Some(conversation_id) = broker.resolve(&request_id, false) {
            let _ = app.emit(
                APPROVAL_EVENT,
                &ApprovalEvent::Resolved {
                    request_id,
                    conversation_id,
                    approved: false,
                },
            );
        }
        return Err("隐私锁或演示模式已开启，无法授权执行".into());
    }
    Ok(broker.resolve(&request_id, approved).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn broker_resolves_and_cancels_scoped_to_conversation() {
        let broker = ApprovalBroker::new();
        let (tx1, rx1) = oneshot::channel();
        let (tx2, rx2) = oneshot::channel();
        let (tx3, rx3) = oneshot::channel();
        broker.insert("r1".into(), "c1".into(), tx1);
        broker.insert("r2".into(), "c1".into(), tx2);
        broker.insert("r3".into(), "c2".into(), tx3);

        assert_eq!(broker.resolve("r1", true).as_deref(), Some("c1"));
        assert!(rx1.await.unwrap());

        let cancelled = broker.cancel_conversation("c1");
        assert_eq!(cancelled, vec!["r2".to_string()]);
        assert!(!rx2.await.unwrap());

        assert_eq!(broker.resolve("r3", true).as_deref(), Some("c2"));
        assert!(rx3.await.unwrap());
        assert!(broker.resolve("r3", false).is_none());
    }
}
