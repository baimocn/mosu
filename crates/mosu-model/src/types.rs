//! Unified IM domain models for WeChat and QQ NT.

use std::fmt;

use serde::{Deserialize, Serialize};

/// Supported instant-messaging data sources.
#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Default, Serialize, Deserialize,
)]
pub enum SourceKind {
    /// WeChat (PC 4.x / Linux).
    #[default]
    #[serde(rename = "wechat", alias = "WeChat", alias = "we_chat")]
    WeChat,
    /// QQ NT (Desktop 9.9.x+ / NTQQ).
    #[serde(rename = "qqnt", alias = "QqNt", alias = "qq_nt")]
    QqNt,
}

impl SourceKind {
    /// Canonical lowercase identifier string for the data source.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::WeChat => "wechat",
            Self::QqNt => "qqnt",
        }
    }
}

impl fmt::Display for SourceKind {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Logged-in IM account metadata.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Account {
    pub id: String,
    pub source: SourceKind,
    pub display_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub data_dir: Option<String>,
}

/// Contact or group entry normalized across data sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Contact {
    pub id: String,
    pub source: SourceKind,
    pub nickname: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub remark: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub alias: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
    #[serde(default)]
    pub is_group: bool,
}

impl Contact {
    /// Returns the preferred human-readable display name (`remark` -> `nickname` -> `id`).
    #[must_use]
    pub fn display_name(&self) -> &str {
        if let Some(remark) = self.remark.as_deref().filter(|s| !s.is_empty()) {
            return remark;
        }
        if !self.nickname.is_empty() {
            return &self.nickname;
        }
        &self.id
    }
}

/// Category of a chat session.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SessionKind {
    #[default]
    Direct,
    Group,
    Official,
    System,
}

/// Normalized conversation/session summary.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Session {
    pub id: String,
    pub source: SourceKind,
    pub kind: SessionKind,
    pub title: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_ts_ms: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub last_message_preview: Option<String>,
    #[serde(default)]
    pub message_count: u64,
    #[serde(default)]
    pub unread_count: u64,
    #[serde(default)]
    pub is_pinned: bool,
    #[serde(default)]
    pub is_muted: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub avatar: Option<String>,
}

/// Normalized message payload category.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MessageKind {
    Text,
    Image,
    Voice,
    Video,
    File,
    Emoticon,
    System,
    Quote,
    Forward,
    #[default]
    Unknown,
}

/// Kind of media attachment referenced by a message or moment.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MediaKind {
    Image,
    Voice,
    Video,
    File,
    Emoticon,
    Thumbnail,
    #[default]
    Other,
}

/// Stable reason codes shared by the local archive worker and desktop views.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ArchiveProblem {
    MissingToken,
    Expired,
    AccessDenied,
    NoUrl,
    BlockedUrl,
    Oversize,
    Unavailable,
    Rejected,
    RateLimited,
    Network,
    Service,
    Incomplete,
    Storage,
    Decode,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ArchiveFailure {
    pub reason: ArchiveProblem,
    pub http_status: Option<u16>,
    pub attempts: u32,
    pub last_attempt_ms: i64,
    pub retry_at_ms: Option<i64>,
}

/// Reference to an attached or embedded media asset.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MediaRef {
    pub kind: MediaKind,
    /// WeChat media identity within the feed. Keep as text (may exceed JS integer precision).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sns_media_id: Option<String>,
    /// Encoded original, never served as an image or video.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub source_local_path: Option<String>,
    /// Secondary WeChat cache copy verified byte-for-byte against the local original.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub cache_local_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub archive_failure: Option<ArchiveFailure>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub md5: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub size_bytes: Option<u64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_url: Option<String>,
    /// Preview URLs have their own metadata. Never reuse the original's credentials.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_enc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_enc_idx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb_local_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enc_key: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub enc_idx: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub token: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub width: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub height: Option<u32>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub duration_secs: Option<u32>,
}

impl MediaRef {
    /// Creates a new [`MediaRef`] of the given kind with optional fields unset.
    #[must_use]
    pub fn new(kind: MediaKind) -> Self {
        Self {
            kind,
            ..Self::default()
        }
    }

    /// Sets the content MD5 digest.
    #[must_use]
    pub fn with_md5(mut self, md5: impl Into<String>) -> Self {
        self.md5 = Some(md5.into());
        self
    }

    /// Sets the local file path (encrypted or plaintext).
    #[must_use]
    pub fn with_local_path(mut self, path: impl Into<String>) -> Self {
        self.local_path = Some(path.into());
        self
    }

    /// Sets the media byte size.
    #[must_use]
    pub fn with_size_bytes(mut self, size_bytes: u64) -> Self {
        self.size_bytes = Some(size_bytes);
        self
    }

    /// Sets the original remote media URL.
    #[must_use]
    pub fn with_url(mut self, url: impl Into<String>) -> Self {
        self.url = Some(url.into());
        self
    }

    /// Sets the remote thumbnail URL.
    #[must_use]
    pub fn with_thumb_url(mut self, thumb_url: impl Into<String>) -> Self {
        self.thumb_url = Some(thumb_url.into());
        self
    }
}

/// Decoded or located media payload returned by [`crate::ChatDataSource::resolve_media`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct ResolvedMedia {
    pub kind: MediaKind,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub local_path: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub mime_type: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub bytes: Vec<u8>,
}

/// Unified chat message across WeChat and QQ NT.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Message {
    pub id: String,
    pub session_id: String,
    pub source: SourceKind,
    pub kind: MessageKind,
    pub timestamp_ms: i64,
    pub is_self: bool,
    pub sender_id: String,
    pub sender_name: String,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub media: Option<MediaRef>,
    pub raw_type: i32,
}

/// Comment attached to a social feed [`Moment`].
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MomentComment {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub comment_id: Option<String>,
    pub author_id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_name: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_id: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reply_to_name: Option<String>,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub timestamp_ms: Option<i64>,
}

/// Unified social feed / Moments entry.
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct Moment {
    pub id: String,
    pub source: SourceKind,
    pub author_id: String,
    pub author_name: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub author_avatar: Option<String>,
    pub timestamp_ms: i64,
    pub content: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub location: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_title: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link_thumb: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub content_style: Option<i32>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub media: Vec<MediaRef>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub likes: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<MomentComment>,
}
