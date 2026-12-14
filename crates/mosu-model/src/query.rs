//! Query and search models for unified IM retrieval.

use serde::{Deserialize, Serialize};

use crate::types::{Message, MessageKind, SourceKind};

/// Default page limit applied to [`MessageQuery`] and [`SearchQuery`].
pub const DEFAULT_QUERY_LIMIT: usize = 100;

/// Filter and pagination parameters for querying messages.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct MessageQuery {
    pub session_id: Option<String>,
    pub source: Option<SourceKind>,
    pub start_ts_ms: Option<i64>,
    pub end_ts_ms: Option<i64>,
    pub kinds: Vec<MessageKind>,
    pub limit: usize,
    pub offset: usize,
}

impl Default for MessageQuery {
    fn default() -> Self {
        Self {
            session_id: None,
            source: None,
            start_ts_ms: None,
            end_ts_ms: None,
            kinds: Vec::new(),
            limit: DEFAULT_QUERY_LIMIT,
            offset: 0,
        }
    }
}

impl MessageQuery {
    /// Creates a query scoped to a specific session with default pagination.
    #[must_use]
    pub fn for_session(session_id: impl Into<String>) -> Self {
        Self {
            session_id: Some(session_id.into()),
            ..Self::default()
        }
    }

    /// Restricts the query to a specific IM source.
    #[must_use]
    pub fn with_source(mut self, source: SourceKind) -> Self {
        self.source = Some(source);
        self
    }

    /// Restricts the query to an inclusive timestamp range in milliseconds.
    #[must_use]
    pub fn with_time_range(mut self, start_ts_ms: Option<i64>, end_ts_ms: Option<i64>) -> Self {
        self.start_ts_ms = start_ts_ms;
        self.end_ts_ms = end_ts_ms;
        self
    }

    /// Filters messages by kind (empty means all kinds).
    #[must_use]
    pub fn with_kinds(mut self, kinds: Vec<MessageKind>) -> Self {
        self.kinds = kinds;
        self
    }

    /// Sets pagination `limit` and `offset`.
    #[must_use]
    pub fn with_pagination(mut self, limit: usize, offset: usize) -> Self {
        self.limit = limit;
        self.offset = offset;
        self
    }
}

/// Full-text search parameters across unified sessions and sources.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct SearchQuery {
    pub keyword: String,
    pub session_id: Option<String>,
    pub source: Option<SourceKind>,
    pub start_ts_ms: Option<i64>,
    pub end_ts_ms: Option<i64>,
    pub kinds: Vec<MessageKind>,
    pub limit: usize,
    pub offset: usize,
}

impl Default for SearchQuery {
    fn default() -> Self {
        Self {
            keyword: String::new(),
            session_id: None,
            source: None,
            start_ts_ms: None,
            end_ts_ms: None,
            kinds: Vec::new(),
            limit: DEFAULT_QUERY_LIMIT,
            offset: 0,
        }
    }
}

impl SearchQuery {
    /// Creates a search query for the given keyword with default pagination.
    #[must_use]
    pub fn new(keyword: impl Into<String>) -> Self {
        Self {
            keyword: keyword.into(),
            ..Self::default()
        }
    }
}

/// Single matched message item returned inside [`SearchResult`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct SearchHit {
    pub message: Message,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub snippet: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub score: Option<f32>,
}

/// Paginated search output returned by index or search backends.
#[derive(Debug, Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct SearchResult {
    pub total: usize,
    pub hits: Vec<SearchHit>,
    #[serde(default)]
    pub limit: usize,
    #[serde(default)]
    pub offset: usize,
    #[serde(default)]
    pub truncated: bool,
}
